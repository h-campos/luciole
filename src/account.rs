//! Connexion aux agendas Google et Outlook, dans le navigateur : Luciole ne voit jamais le mot de passe.
//! Le navigateur rend un code à une adresse de ce PC. Il est échangé contre une clé qui permet seulement de lire l'agenda,
//! gardée chiffrée par Windows pour cette session.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Data::Json::JsonObject;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::*;
use windows::core::HSTRING;

use crate::agenda::{Event, date, iso};
use crate::{data_dir, http};

const DAY: i64 = 1440;
/// Temps laissé pour terminer dans le navigateur.
const PATIENCE: Duration = Duration::from_secs(5 * 60);

/// Ce qu'il faut pour se connecter à un service, dans l'ordre de `panel::SERVICES`.
/// Les identifiants désignent Luciole, pas une personne ; ils sont donnés à la compilation, et sans eux il reste les liens.
#[derive(Clone, Copy)]
struct Provider {
    client: Option<&'static str>,
    secret: Option<&'static str>,
    page: &'static str,
    /// Hôte et chemin qui échangent le code, puis renouvellent l'accès.
    keys: (&'static str, &'static str),
    api: &'static str,
    /// Adresse de retour sur ce PC, sans le port.
    back: &'static str,
    ask: &'static str,
    file: &'static str,
}

const PROVIDERS: [Provider; 2] = [
    Provider {
        client: option_env!("LUCIOLE_GOOGLE_CLIENT"),
        secret: option_env!("LUCIOLE_GOOGLE_SECRET"),
        page: "https://accounts.google.com/o/oauth2/v2/auth",
        keys: ("oauth2.googleapis.com", "/token"),
        api: "www.googleapis.com",
        back: "http://127.0.0.1",
        ask: "scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcalendar.events.owned.readonly&prompt=consent%20select_account",
        file: "compte-google",
    },
    Provider {
        client: option_env!("LUCIOLE_MICROSOFT_CLIENT"),
        secret: None,
        page: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
        keys: ("login.microsoftonline.com", "/common/oauth2/v2.0/token"),
        api: "graph.microsoft.com",
        back: "http://localhost",
        ask: "scope=offline_access%20https%3A%2F%2Fgraph.microsoft.com%2FCalendars.Read&prompt=select_account",
        file: "compte-outlook",
    },
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Failure {
    /// Refusé dans le navigateur, par la personne ou par son entreprise.
    Refused,
    /// Connecté, mais sans accepter la lecture de l'agenda.
    Unticked,
    Silent,
    /// Personne n'a terminé dans le navigateur.
    Late,
    Local,
}

impl Failure {
    pub fn text(self) -> &'static str {
        match self {
            Self::Refused => "Connexion refusée. Si ton entreprise la bloque, relie ton agenda « Par un lien ».",
            Self::Unticked => "La lecture de l’agenda n’a pas été acceptée. Recommence en cochant la case de l’agenda.",
            Self::Silent => "Pas de réponse du service. Vérifie ta connexion à Internet, puis recommence.",
            Self::Late => "La connexion n’a pas été terminée dans le navigateur. Tu peux recommencer.",
            Self::Local => "Impossible de préparer la connexion sur ce PC.",
        }
    }
}

fn given(value: Option<&'static str>) -> Option<&'static str> {
    value.filter(|v| !v.is_empty())
}

/// Cette version de Luciole sait se connecter à ce service.
pub fn available(service: usize) -> bool {
    given(PROVIDERS[service].client).is_some()
}

/// Se connecte. Bloque jusqu'à la fin dans le navigateur ; `None` si `stop` a tout annulé.
pub fn connect(service: usize, stop: &AtomicBool, show: impl FnOnce(String)) -> Option<Result<(), Failure>> {
    let done = PROVIDERS[service].connect(stop, show);
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    Some(done.and_then(|key| store(PROVIDERS[service].file, None, &key).ok_or(Failure::Local)))
}

pub fn connected(service: usize) -> bool {
    path(PROVIDERS[service].file).exists()
}

/// Oublie la clé de ce PC. Un autre PC connecté au même compte n'est pas touché.
pub fn forget(service: usize) {
    let _guard = FILES.lock();
    _ = std::fs::remove_file(path(PROVIDERS[service].file));
}

/// Accès en cours, valables environ une heure et gardés seulement en mémoire.
#[derive(Default)]
pub struct Sessions([Option<Session>; 2]);

struct Session {
    token: String,
    until: Instant,
    /// Clé dont il vient : après un changement de compte, il ne vaut plus rien.
    key: String,
}

impl Sessions {
    /// Rendez-vous de [`from`, `to`[, en minutes locales. `Err(true)` s'il faut se reconnecter, `Err(false)` pour une panne passagère.
    pub fn read(&mut self, service: usize, from: i64, to: i64, now: (i64, i64), to_local: &dyn Fn(&str, i64) -> i64) -> Result<Vec<Event>, bool> {
        let p = &PROVIDERS[service];
        p.read(&mut self.0[service], service == 0, (from, to), now, to_local)
    }
}

const FORM: &str = "Content-Type: application/x-www-form-urlencoded\r\n";

impl Provider {
    fn connect(&self, stop: &AtomicBool, show: impl FnOnce(String)) -> Result<String, Failure> {
        let client = given(self.client).ok_or(Failure::Local)?;
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| Failure::Local)?;
        let port = listener.local_addr().map_err(|_| Failure::Local)?.port();
        listener.set_nonblocking(true).map_err(|_| Failure::Local)?;
        // Le code ne sert qu'à qui connaît `secret`, et `state` écarte toute réponse que Luciole n'a pas demandée.
        let (secret, state) = (random().ok_or(Failure::Local)?, random().ok_or(Failure::Local)?);
        let mut sum = [0; 32];
        unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, secret.as_bytes(), &mut sum).ok().map_err(|_| Failure::Local)? };
        let back = format!("{}:{port}", self.back);
        show(format!(
            "{}?client_id={}&response_type=code&redirect_uri={}&{}&state={state}&code_challenge={}&code_challenge_method=S256",
            self.page, encode(client), encode(&back), self.ask, base64(&sum)
        ));
        let (code, mut browser) = answer(&listener, &state, stop)?;
        let done = code.and_then(|code| {
            let asked = format!("grant_type=authorization_code&code={}&redirect_uri={}&code_verifier={secret}", encode(&code), encode(&back));
            let json = self.exchange(&asked).map_err(|refused| if refused { Failure::Refused } else { Failure::Silent })?;
            // Google laisse décocher une permission.
            if text(&json, "scope").is_some_and(|s| !s.to_lowercase().contains("calendar")) {
                return Err(Failure::Unticked);
            }
            text(&json, "refresh_token").ok_or(Failure::Refused)
        });
        let (title, detail) = match &done {
            Ok(_) => ("C’est connecté", "Tu peux fermer cet onglet et revenir à Luciole."),
            Err(e) => ("Pas connecté", e.text()),
        };
        reply(&mut browser, "200 OK", &include_str!("../assets/retour.html").replace("{titre}", title).replace("{detail}", detail));
        done
    }

    /// `Err(true)` si le service refuse, `Err(false)` s'il ne répond pas.
    fn exchange(&self, asked: &str) -> Result<JsonObject, bool> {
        let mut form = format!("client_id={}&{asked}", encode(given(self.client).ok_or(true)?));
        if let Some(secret) = given(self.secret) {
            form += &format!("&client_secret={}", encode(secret));
        }
        let mut body = Vec::new();
        match http::request("POST", self.keys.0, self.keys.1, FORM, form.as_bytes(), |b| body.extend_from_slice(b)) {
            Ok(200) => parse(&body).ok_or(false),
            Ok(400 | 401) => Err(true),
            _ => Err(false),
        }
    }

    fn read(&self, session: &mut Option<Session>, google: bool, range: (i64, i64), now: (i64, i64), to_local: &dyn Fn(&str, i64) -> i64) -> Result<Vec<Event>, bool> {
        let path = if google { google_path(range, now) } else { outlook_path(range, now) };
        for fresh in [false, true] {
            let key = load(self.file).ok_or(true)?;
            if fresh || session.as_ref().is_none_or(|s| s.key != key || s.until < Instant::now()) {
                *session = Some(self.renew(key)?);
            }
            let Some(s) = session.as_ref() else { break };
            let mut body = Vec::new();
            let headers = format!("Authorization: Bearer {}\r\nPrefer: outlook.timezone=\"UTC\"\r\n", s.token);
            match http::request("GET", self.api, &path, &headers, &[], |b| body.extend_from_slice(b)) {
                Ok(200) => return parse(&body).map(|json| events(&json, google, range, to_local)).ok_or(false),
                // L'accès a pu être coupé avant l'heure : un seul nouvel essai avec un accès neuf.
                Ok(401) if !fresh => {}
                Ok(401 | 403) => return Err(true),
                _ => return Err(false),
            }
        }
        Err(true)
    }

    fn renew(&self, key: String) -> Result<Session, bool> {
        let json = self.exchange(&format!("grant_type=refresh_token&refresh_token={}", encode(&key)))?;
        let token = text(&json, "access_token").ok_or(false)?;
        let lasts = json.GetNamedNumber(&HSTRING::from("expires_in")).unwrap_or(3600.0).clamp(0.0, 86_400.0) as u64;
        // Microsoft donne une nouvelle clé à chaque fois ; l'ancienne finit par expirer.
        let key = match text(&json, "refresh_token") {
            Some(new) if new != key && store(self.file, Some(&key), &new).is_some() => new,
            _ => key,
        };
        Ok(Session { token, until: Instant::now() + Duration::from_secs(lasts.saturating_sub(120)), key })
    }
}

/// Attend que le navigateur revienne avec un code, ou avec un refus. Toute autre visite est ignorée.
fn answer(listener: &TcpListener, state: &str, stop: &AtomicBool) -> Result<(Result<String, Failure>, TcpStream), Failure> {
    let end = Instant::now() + PATIENCE;
    while Instant::now() < end && !stop.load(Ordering::Relaxed) {
        let Ok((mut browser, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(150));
            continue;
        };
        let query = question(&mut browser).unwrap_or_default();
        let find = |name: &str| query.split('&').filter_map(|p| p.split_once('=')).find(|(n, _)| *n == name).map(|(_, v)| decode(v));
        if find("state").as_deref() != Some(state) {
            reply(&mut browser, "404 Not Found", "");
            continue;
        }
        return Ok((find("code").ok_or(Failure::Refused), browser));
    }
    Err(Failure::Late)
}

/// Ce qui suit le « ? » dans l'adresse demandée par le navigateur.
fn question(browser: &mut TcpStream) -> Option<String> {
    browser.set_nonblocking(false).ok()?;
    browser.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut seen = Vec::new();
    let mut part = [0; 2048];
    while !seen.windows(4).any(|w| w == b"\r\n\r\n") && seen.len() < 32 * 1024 {
        match browser.read(&mut part).ok()? {
            0 => break,
            n => seen.extend_from_slice(&part[..n]),
        }
    }
    let head = String::from_utf8_lossy(&seen);
    let target = head.lines().next()?.strip_prefix("GET ")?.split(' ').next()?;
    Some(target.split_once('?')?.1.to_owned())
}

fn reply(browser: &mut TcpStream, status: &str, page: &str) {
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n", page.len());
    _ = browser.write_all(head.as_bytes()).and_then(|()| browser.write_all(page.as_bytes())).and_then(|()| browser.flush());
}

/// Bornes en temps universel, avec un jour de marge : le tri exact se fait ensuite à l'heure du PC.
fn bounds((from, to): (i64, i64), (local, utc): (i64, i64)) -> [String; 2] {
    [from - DAY, to + DAY].map(|t| {
        let t = t - local + utc;
        let (y, m, d) = date(t.div_euclid(DAY));
        format!("{y:04}-{m:02}-{d:02}T{:02}%3A{:02}%3A00Z", t.rem_euclid(DAY) / 60, t.rem_euclid(60))
    })
}

fn google_path(range: (i64, i64), now: (i64, i64)) -> String {
    let [from, to] = bounds(range, now);
    format!("/calendar/v3/calendars/primary/events?singleEvents=true&orderBy=startTime&timeZone=UTC&maxResults=250&timeMin={from}&timeMax={to}&fields=items(summary,status,eventType,start,end,attendees(self,responseStatus))")
}

fn outlook_path(range: (i64, i64), now: (i64, i64)) -> String {
    let [from, to] = bounds(range, now);
    format!("/v1.0/me/calendarView?startDateTime={from}&endDateTime={to}&$select=subject,start,end,isAllDay,isCancelled,responseStatus,webLink&$orderby=start/dateTime&$top=250")
}

/// Les rendez-vous d'une réponse, à l'heure du PC, sans ceux qui sont annulés ou refusés.
fn events(json: &JsonObject, google: bool, (from, to): (i64, i64), to_local: &dyn Fn(&str, i64) -> i64) -> Vec<Event> {
    let list = json.GetNamedArray(&HSTRING::from(if google { "items" } else { "value" }));
    let each = list.iter().flat_map(|l| (0..l.Size().unwrap_or(0)).filter_map(|i| l.GetObjectAt(i).ok()));
    let mut found: Vec<Event> = each.filter_map(|e| if google { google_event(&e, to_local) } else { outlook_event(&e, to_local) }).filter(|e| e.start < to && (e.end > from || e.start >= from)).collect();
    found.sort_by(|a, b| (a.start, a.end, &a.title).cmp(&(b.start, b.end, &b.title)));
    found
}

fn google_event(e: &JsonObject, to_local: &dyn Fn(&str, i64) -> i64) -> Option<Event> {
    // Le lieu de travail (« Bureau », « Maison ») n'est pas un rendez-vous.
    if text(e, "status").as_deref() == Some("cancelled") || text(e, "eventType").as_deref() == Some("workingLocation") {
        return None;
    }
    if let Ok(guests) = e.GetNamedArray(&HSTRING::from("attendees")) {
        let declined = |g: JsonObject| g.GetNamedBoolean(&HSTRING::from("self")).unwrap_or(false) && text(&g, "responseStatus").as_deref() == Some("declined");
        if (0..guests.Size().ok()?).filter_map(|i| guests.GetObjectAt(i).ok()).any(declined) {
            return None;
        }
    }
    let at = |name: &str| {
        let when = e.GetNamedObject(&HSTRING::from(name)).ok()?;
        text(&when, "dateTime").and_then(|t| iso(&t)).map(|t| (to_local("UTC", t), false)).or_else(|| Some((iso(&text(&when, "date")?)?, true)))
    };
    let ((start, all_day), (end, _)) = (at("start")?, at("end")?);
    Some(Event { start, end, title: title(text(e, "summary")), all_day, home: Event::GOOGLE })
}

fn outlook_event(e: &JsonObject, to_local: &dyn Fn(&str, i64) -> i64) -> Option<Event> {
    let yes = |name: &str| e.GetNamedBoolean(&HSTRING::from(name)).unwrap_or(false);
    let answer = e.GetNamedObject(&HSTRING::from("responseStatus")).ok().and_then(|r| text(&r, "response"));
    if yes("isCancelled") || answer.as_deref() == Some("declined") {
        return None;
    }
    let all_day = yes("isAllDay");
    // Une journée entière va de minuit à minuit, quel que soit le fuseau annoncé.
    let at = |name: &str| iso(&text(&e.GetNamedObject(&HSTRING::from(name)).ok()?, "dateTime")?).map(|t| if all_day { (t + DAY / 2).div_euclid(DAY) * DAY } else { to_local("UTC", t) });
    let home = if text(e, "webLink").is_some_and(|l| l.starts_with("https://outlook.live.com/")) { Event::OUTLOOK_HOME } else { Event::OUTLOOK_WORK };
    Some(Event { start: at("start")?, end: at("end")?, title: title(text(e, "subject")), all_day, home })
}

fn title(given: Option<String>) -> String {
    given.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Sans titre".into())
}

fn text(json: &JsonObject, name: &str) -> Option<String> {
    json.GetNamedString(&HSTRING::from(name)).ok().map(|s| s.to_string_lossy())
}

fn parse(body: &[u8]) -> Option<JsonObject> {
    JsonObject::Parse(&HSTRING::from(String::from_utf8_lossy(body).as_ref())).ok()
}

/// Un seul fil à la fois touche aux clés : une connexion et un renouvellement peuvent se croiser.
static FILES: Mutex<()> = Mutex::new(());

fn path(file: &str) -> PathBuf {
    data_dir().join(file)
}

fn load(file: &str) -> Option<String> {
    String::from_utf8(sealed(&std::fs::read(path(file)).ok()?, false)?).ok()
}

/// Range une clé. Avec `old`, seulement si c'est encore elle qui est rangée.
fn store(file: &str, old: Option<&str>, key: &str) -> Option<()> {
    let _guard = FILES.lock();
    if old.is_some() && load(file).as_deref() != old {
        return None;
    }
    std::fs::create_dir_all(data_dir()).ok()?;
    std::fs::write(path(file), sealed(key.as_bytes(), true)?).ok()
}

/// Chiffre ou déchiffre avec Windows : illisible depuis une autre session ou un autre PC.
fn sealed(data: &[u8], seal: bool) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as _ };
    let mut to = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if seal { CryptProtectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to) } else { CryptUnprotectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to) }.ok()?;
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(to.pbData as _)));
        Some(out)
    }
}

fn random() -> Option<String> {
    let mut bytes = [0; 32];
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG).ok().ok()? };
    Some(base64(&bytes))
}

/// Base64 des adresses web, sans remplissage.
fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let group = |c: &[u8]| {
        let n = c.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        (0..=c.len()).map(|i| LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char).collect::<String>()
    };
    bytes.chunks(3).map(group).collect()
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn decode(s: &str) -> String {
    let mut out = Vec::new();
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'+' => b' ',
            b'%' => {
                let hex = [bytes.next().unwrap_or(b'0'), bytes.next().unwrap_or(b'0')];
                std::str::from_utf8(&hex).ok().and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(b'?')
            }
            b => b,
        });
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const NOON: i64 = 20_000 * DAY + 720;

    /// Un faux service : répond à chaque demande avec `say(demande entière)`, et s'arrête avec le programme de test.
    fn service(say: impl Fn(&str) -> (u32, String) + Send + 'static) -> &'static str {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let host = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let (mut all, mut part) = (Vec::new(), [0; 4096]);
                loop {
                    let n = stream.read(&mut part).unwrap_or(0);
                    all.extend_from_slice(&part[..n]);
                    let seen = String::from_utf8_lossy(&all);
                    let long = seen.lines().find_map(|l| l.strip_prefix("Content-Length: ")).map_or(0, |v| v.parse().unwrap());
                    if n == 0 || seen.split_once("\r\n\r\n").is_some_and(|(_, body)| body.len() >= long) {
                        break;
                    }
                }
                let (status, body) = say(&String::from_utf8_lossy(&all));
                _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        host.leak()
    }

    fn provider(name: &str, host: &'static str) -> Provider {
        let file = std::env::temp_dir().join(format!("luciole-essai-{name}-{}", std::process::id()));
        _ = std::fs::remove_file(&file);
        Provider { client: Some("client"), secret: Some("s&cret"), page: "https://exemple.fr/ouvrir", keys: (host, "/token"), api: host, back: "http://127.0.0.1", ask: "scope=x", file: file.to_string_lossy().into_owned().leak() }
    }

    fn field(text: &str, name: &str) -> String {
        text.split(['&', '?', ' ', '\n']).filter_map(|p| p.split_once('=')).find(|(n, _)| *n == name).map(|(_, v)| decode(v)).unwrap_or_default()
    }

    /// Visite une adresse comme le ferait le navigateur.
    fn visit(back: &str, path: &str) -> String {
        let mut s = TcpStream::connect(back.strip_prefix("http://").unwrap()).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut page = String::new();
        _ = s.read_to_string(&mut page);
        page
    }

    fn sign(p: &Provider, reply: &'static str) -> (Result<String, Failure>, String) {
        let (tell, page) = std::sync::mpsc::channel();
        let done = p.connect(&AtomicBool::new(false), |url| {
            std::thread::spawn(move || {
                let (back, state) = (field(&url, "redirect_uri"), field(&url, "state"));
                assert!(visit(&back, "/favicon.ico").starts_with("HTTP/1.1 404"));
                assert!(visit(&back, "/?code=vol&state=autre").starts_with("HTTP/1.1 404"));
                _ = tell.send(visit(&back, &format!("/?{reply}&state={state}")));
            });
        });
        (done, page.recv().unwrap())
    }

    #[test]
    fn connexion() {
        let host = service(|asked| {
            let secret = field(asked.rsplit("\r\n").next().unwrap(), "code_verifier");
            assert_eq!((secret.len(), field(asked, "client_secret").as_str(), field(asked, "client_id").is_empty()), (43, "s&cret", false));
            match field(asked, "code").as_str() {
                "bon/code" => (200, r#"{"access_token":"a","refresh_token":"clé 1","expires_in":3600,"scope":"https://x/Calendars.Read"}"#.into()),
                "sans" => (200, r#"{"access_token":"a","refresh_token":"clé 1","scope":"openid"}"#.into()),
                _ => (400, r#"{"error":"invalid_grant"}"#.into()),
            }
        });
        let p = provider("connexion", host);
        let (done, page) = sign(&p, "code=bon%2Fcode");
        assert_eq!(done, Ok("clé 1".into()));
        assert!(page.contains("C’est connecté") && !page.contains("{titre}"), "{page}");
        assert_eq!(sign(&p, "code=sans").0, Err(Failure::Unticked));
        assert_eq!(sign(&p, "code=faux").0, Err(Failure::Refused));
        let (done, page) = sign(&p, "error=access_denied");
        assert!(done == Err(Failure::Refused) && page.contains("Pas connecté"));
        // Annulée avant la fin.
        let start = Instant::now();
        assert_eq!(p.connect(&AtomicBool::new(true), |_| ()), Err(Failure::Late));
        assert!(start.elapsed() < Duration::from_secs(1));
        assert_eq!(Provider { client: Some(""), ..p }.connect(&AtomicBool::new(false), |_| ()), Err(Failure::Local));
    }

    #[test]
    fn relevé() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        let host = service(move |asked| {
            let key = field(asked.rsplit("\r\n").next().unwrap(), "refresh_token");
            let mut seen = seen.lock().unwrap();
            if asked.starts_with("POST") {
                seen.push(key.clone());
                return match key.as_str() {
                    "k1" => (200, r#"{"access_token":"vieux","refresh_token":"k2","expires_in":3600}"#.into()),
                    "k2" => (200, r#"{"access_token":"neuf","expires_in":3600}"#.into()),
                    "panne" => (503, String::new()),
                    _ => (400, r#"{"error":"invalid_grant"}"#.into()),
                };
            }
            seen.push(asked.lines().find(|l| l.starts_with("Authorization")).unwrap().into());
            if asked.contains("Bearer vieux") { (401, String::new()) } else { (200, r#"{"items":[]}"#.into()) }
        });
        let p = provider("relevé", host);
        let mut session = None;
        let mut read = || p.read(&mut session, true, (NOON - 720, NOON + 7 * DAY), (NOON, NOON - 60), &|_, t| t + 60);
        assert_eq!(read(), Err(true)); // pas de clé
        store(p.file, None, "k1").unwrap();
        assert!(!std::fs::read(p.file).unwrap().windows(2).any(|w| w == b"k1"), "la clé est lisible sur le disque");
        assert_eq!((read(), read()), (Ok(vec![]), Ok(vec![])));
        assert_eq!(std::mem::take(&mut *calls.lock().unwrap()), ["k1", "Authorization: Bearer vieux", "k2", "Authorization: Bearer neuf", "Authorization: Bearer neuf"]);
        assert_eq!(load(p.file).as_deref(), Some("k2"));
        // Un renouvellement ne remplace pas la clé d'un compte connecté entre-temps.
        assert!(store(p.file, Some("k1"), "k9").is_none());
        store(p.file, None, "panne").unwrap();
        assert_eq!(read(), Err(false));
        store(p.file, None, "coupée").unwrap();
        assert_eq!(read(), Err(true));
        std::fs::remove_file(p.file).unwrap();
    }

    #[test]
    fn rendez_vous() {
        let day = |d: i64| { let (y, m, d) = date(20_000 + d); format!("{y:04}-{m:02}-{d:02}") };
        let show = |json: &str, google| {
            let list = events(&JsonObject::Parse(&HSTRING::from(json)).unwrap(), google, (NOON - 720, NOON - 720 + 7 * DAY), &|_, t| t + 60);
            list.into_iter().map(|e| (e.start - 20_000 * DAY, e.end - e.start, e.title, e.all_day, e.home)).collect::<Vec<_>>()
        };
        let (d0, d1, d2, d9) = (day(0), day(1), day(2), day(9));
        let google = format!(r#"{{"items":[
            {{"summary":"Point","status":"confirmed","start":{{"dateTime":"{d0}T08:00:00Z"}},"end":{{"dateTime":"{d0}T08:30:00Z"}},"attendees":[{{"responseStatus":"declined"}},{{"self":true,"responseStatus":"accepted"}}]}},
            {{"summary":"Refusé","start":{{"dateTime":"{d0}T09:00:00Z"}},"end":{{"dateTime":"{d0}T09:30:00Z"}},"attendees":[{{"self":true,"responseStatus":"declined"}}]}},
            {{"status":"cancelled","start":{{"date":"{d0}"}},"end":{{"date":"{d1}"}}}},
            {{"summary":"Bureau","eventType":"workingLocation","start":{{"date":"{d0}"}},"end":{{"date":"{d1}"}}}},
            {{"start":{{"date":"{d1}"}},"end":{{"date":"{d2}"}}}},
            {{"summary":"Trop loin","start":{{"date":"{d9}"}},"end":{{"date":"{d9}"}}}},
            {{"summary":"Abîmé"}}]}}"#);
        assert_eq!(show(&google, true), [(9 * 60, 30, "Point".into(), false, Event::GOOGLE), (DAY, DAY, "Sans titre".into(), true, Event::GOOGLE)]);
        let outlook = format!(r#"{{"value":[
            {{"subject":" Réunion ","isAllDay":false,"isCancelled":false,"responseStatus":{{"response":"organizer"}},"webLink":"https://outlook.office365.com/owa/?itemid=1","start":{{"dateTime":"{d0}T13:00:00.0000000","timeZone":"UTC"}},"end":{{"dateTime":"{d0}T14:00:00.0000000","timeZone":"UTC"}}}},
            {{"subject":"Congé","isAllDay":true,"webLink":"https://outlook.live.com/owa/?itemid=2","start":{{"dateTime":"{d0}T23:00:00.0000000"}},"end":{{"dateTime":"{d1}T23:00:00.0000000"}}}},
            {{"subject":"Refusé","responseStatus":{{"response":"declined"}},"start":{{"dateTime":"{d0}T13:00:00.0000000"}},"end":{{"dateTime":"{d0}T14:00:00.0000000"}}}},
            {{"subject":"Annulé","isCancelled":true,"start":{{"dateTime":"{d0}T13:00:00.0000000"}},"end":{{"dateTime":"{d0}T14:00:00.0000000"}}}}]}}"#);
        assert_eq!(show(&outlook, false), [(14 * 60, 60, "Réunion".into(), false, Event::OUTLOOK_WORK), (DAY, DAY, "Congé".into(), true, Event::OUTLOOK_HOME)]);
        assert!(show("{}", true).is_empty() && show(r#"{"value":3}"#, false).is_empty());
    }

    #[test]
    fn outils() {
        assert_eq!((base64(b"\xfb\xff"), base64(b"abc"), base64(b"a")), ("-_8".into(), "YWJj".into(), "YQ".into()));
        assert_eq!((encode("a b/é"), decode("a+b%2F%C3%A9%")), ("a%20b%2F%C3%A9".into(), "a b/é\u{0}".into()));
        assert_ne!(random(), random());
        assert_eq!(iso("2026-12-22T15:30:00+01:00"), iso("2026-12-22T14:30:00Z"));
        assert_eq!((iso("2026-12-22T14:30:00.0000000"), iso("abc")), (iso("2026-12-22T14:30:00Z"), None));
        // 1 h du matin à Paris le 1er janvier, soit minuit en temps universel : la veille à 23 h moins un jour de marge.
        let midnight = crate::agenda::days(2026, 1, 1) * DAY;
        assert_eq!(bounds((midnight, midnight + 7 * DAY), (midnight + 60, midnight)), ["2025-12-30T23%3A00%3A00Z", "2026-01-08T23%3A00%3A00Z"]);
        assert_eq!(http::request("POST", "127.0.0.1:1", "/", FORM, b"a", |_| ()).is_err(), true);
    }
}
