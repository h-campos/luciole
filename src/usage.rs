//! Usage des IA. Un abonnement se lit avec l'outil officiel de l'IA, déjà connecté : aucun jeton ne passe par ce programme.
//! Une API se lit avec une clé copiée par l'utilisateur, que Windows chiffre pour lui seul dans `cles.txt`.

use std::path::PathBuf;
use std::process::Command;
use std::time::SystemTime;

use windows::Data::Json::{JsonArray, JsonObject};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};
use windows::Win32::System::SystemInformation::GetSystemTime;
use windows::core::HSTRING;

use crate::lang::{Both, say};
use crate::{agenda, data_dir, feeds, http, local_minutes};

/// Ce qu'il faut pour lire une IA : un outil présent sur ce PC, ou une clé.
#[derive(Clone, Copy, PartialEq)]
pub enum Access {
    /// Son fichier, et son nom.
    Tool(&'static str, Both),
    Key,
}

pub struct Source {
    pub name: &'static str,
    pub access: Access,
    /// Page ouverte d'un clic sur la carte.
    pub page: &'static str,
}

pub const COUNT: usize = 8;
const CLAUDE: usize = 0;
const CHATGPT: usize = 1;
pub const COPILOT: usize = 2;
const GEMINI: usize = 3;
pub const OPENAI: usize = 4;
pub const ANTHROPIC: usize = 5;
pub const OPENROUTER: usize = 6;
#[cfg(test)]
const DEEPSEEK: usize = 7;

/// Les abonnements d'abord, puis les API. Les noms servent aussi dans les fichiers.
pub const SOURCES: [Source; COUNT] = [
    Source { name: "Claude", access: Access::Tool("claude", ("Claude Code", "Claude Code")), page: "https://claude.ai/settings/usage" },
    Source { name: "ChatGPT", access: Access::Tool("codex", ("Codex", "Codex")), page: "https://chatgpt.com/codex/settings/usage" },
    Source { name: "Copilot", access: Access::Tool("gh", ("l’outil gh", "the gh tool")), page: "https://github.com/settings/copilot" },
    Source { name: "Gemini", access: Access::Tool("agy", ("Antigravity", "Antigravity")), page: "https://antigravity.google/docs/cli/commands/usage" },
    Source { name: "OpenAI", access: Access::Key, page: "https://platform.openai.com/usage" },
    Source { name: "Anthropic", access: Access::Key, page: "https://platform.claude.com/spending/cost" },
    Source { name: "OpenRouter", access: Access::Key, page: "https://openrouter.ai/activity" },
    Source { name: "DeepSeek", access: Access::Key, page: "https://platform.deepseek.com/usage" },
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Span {
    Session,
    Day,
    Week,
    Month,
    Limit,
}

impl Span {
    const ALL: [Self; 5] = [Self::Session, Self::Day, Self::Week, Self::Month, Self::Limit];

    pub fn name(self) -> &'static str {
        say([("Session", "Session"), ("Jour", "Day"), ("Semaine", "Week"), ("Mois", "Month"), ("Limite", "Limit")][self as usize])
    }

    fn of(minutes: f64) -> Self {
        match minutes as i64 {
            ..=720 => Self::Session,
            ..=2880 => Self::Day,
            ..=20_160 => Self::Week,
            _ => Self::Month,
        }
    }
}

/// Part consommée (%) d'une limite, et sa remise à zéro en minutes locales ; `i64::MAX` quand elle n'est pas connue.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Window {
    pub span: Span,
    pub used: u32,
    pub reset: i64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Money {
    pub amount: f64,
    /// Ce qui reste, ou ce qui a été dépensé depuis le début du mois.
    pub left: bool,
    pub sign: char,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Usage {
    pub windows: Vec<Window>,
    pub money: Option<Money>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Failure {
    /// Pas de réponse, ou une réponse illisible : à retenter.
    Silent,
    /// Clé refusée, ou outil pas connecté : inutile d'insister.
    Refused,
    /// Ni outil ni clé sur ce PC.
    Missing,
}

pub type Answer = Result<Usage, Failure>;

/// Ce qu'on sait d'une IA : son dernier relevé, et pourquoi le suivant n'a pas abouti. Rien des deux : lecture en cours.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct State {
    pub usage: Option<Usage>,
    pub failure: Option<Failure>,
}

pub type States = [State; COUNT];

impl State {
    /// Une panne passagère garde l'ancien relevé ; il n'a plus de sens une fois l'accès perdu.
    pub fn receive(&mut self, answer: Answer) {
        match answer {
            Ok(usage) => (self.usage, self.failure) = (Some(usage), None),
            Err(failure) => {
                self.failure = Some(failure);
                if failure != Failure::Silent {
                    self.usage = None;
                }
            }
        }
    }
}

/// Les IA qui ne sont pas montrées. Copilot attend qu'on le demande : l'outil gh est souvent là pour autre chose.
#[derive(Clone, PartialEq, Debug)]
pub struct Asleep(pub [bool; COUNT]);

impl Default for Asleep {
    fn default() -> Self {
        Self(std::array::from_fn(|i| i == COPILOT))
    }
}

/// Les IA de la carte, dans l'ordre : allumées et reliées. Une clé refusée y reste, pour qu'on la remplace.
pub fn shown<'a>(states: &'a States, asleep: &Asleep) -> Vec<(usize, &'a State)> {
    let there = |i: usize, s: &State| !asleep.0[i] && match s.failure {
        Some(Failure::Missing) => false,
        Some(Failure::Refused) => SOURCES[i].access == Access::Key,
        _ => true,
    };
    states.iter().enumerate().filter(|(i, s)| there(*i, s)).collect()
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default())
}

/// Il y a de quoi lire cette IA sur ce PC : son outil, ou sa clé.
fn ready(source: usize) -> bool {
    match SOURCES[source].access {
        Access::Tool(name, _) => feeds::tool(name).is_some(),
        Access::Key => key_lines().iter().any(|(s, _)| *s == source),
    }
}

/// Lire Claude ou ChatGPT lance un programme plutôt lourd : inutile s'il n'a pas servi depuis, ce que dit la date de ce fichier.
pub fn activity(source: usize) -> Option<SystemTime> {
    let file = match source {
        CLAUDE => ".claude.json",
        CHATGPT => ".codex\\history.jsonl",
        _ => return None,
    };
    std::fs::metadata(home().join(file)).ok()?.modified().ok()
}

/// Minutes entre deux relevés.
pub fn every(source: usize) -> u64 {
    match SOURCES[source].access {
        Access::Tool(..) if matches!(source, CLAUDE | CHATGPT) => 15,
        Access::Tool(..) => 60,
        Access::Key => 30,
    }
}

/// Derniers relevés, pour ne pas démarrer sur une carte vide : « Claude | 0 42 29700000 | 2 61 29710000 | $ 12.5 1 ».
pub fn load() -> States {
    let mut saved = parse_saved(&std::fs::read_to_string(data_dir().join("ia.txt")).unwrap_or_default());
    std::array::from_fn(|i| if ready(i) { State { usage: saved[i].take(), failure: None } } else { State { usage: None, failure: Some(Failure::Missing) } })
}

fn parse_saved(text: &str) -> [Option<Usage>; COUNT] {
    let mut all = [const { None }; COUNT];
    for line in text.lines() {
        let mut parts = line.split(" | ");
        let Some(source) = parts.next().and_then(|name| SOURCES.iter().position(|s| s.name == name)) else { continue };
        let mut usage = Usage::default();
        for f in parts.map(|p| p.split(' ').collect::<Vec<_>>()) {
            let [a, b, c] = f[..] else { continue };
            if let (Some(span), Ok(used), Ok(reset)) = (a.parse().ok().and_then(|i: usize| Span::ALL.get(i)), b.parse(), c.parse()) {
                usage.windows.push(Window { span: *span, used, reset });
            } else if let (Some(sign), Ok(amount)) = (a.chars().next().filter(|c| !c.is_ascii_digit()), b.parse()) {
                usage.money = Some(Money { amount, left: c == "1", sign });
            }
        }
        all[source] = (usage != Usage::default()).then_some(usage);
    }
    all
}

pub fn save(all: &States) {
    _ = std::fs::create_dir_all(data_dir());
    _ = std::fs::write(data_dir().join("ia.txt"), write_saved(&all.each_ref().map(|s| s.usage.as_ref())));
    // Jusqu'à la 1.8, un fichier pour Claude seul.
    _ = std::fs::remove_file(data_dir().join("claude.txt"));
}

fn write_saved(all: &[Option<&Usage>; COUNT]) -> String {
    let line = |(source, usage): (&Source, &Option<&Usage>)| {
        let usage = (*usage)?;
        let windows = usage.windows.iter().map(|w| format!(" | {} {} {}", w.span as usize, w.used, w.reset));
        let money = usage.money.iter().map(|m| format!(" | {} {} {}", m.sign, m.amount, u8::from(m.left)));
        Some(format!("{}{}\n", source.name, windows.chain(money).collect::<String>()))
    };
    SOURCES.iter().zip(all).filter_map(line).collect()
}

/// Limites revenues à zéro depuis leur relevé, à la minute locale `now` : quand ce nombre change, la carte aussi.
pub fn expired(states: &States, now: i64) -> usize {
    states.iter().filter_map(|s| s.usage.as_ref()).flat_map(|u| &u.windows).filter(|w| now >= w.reset).count()
}

pub fn read(source: usize) -> Answer {
    if !ready(source) {
        return Err(Failure::Missing);
    }
    match source {
        CLAUDE => claude(),
        CHATGPT => chatgpt(),
        COPILOT => copilot(),
        GEMINI => gemini(),
        _ => {
            let key = key(source).ok_or(Failure::Refused)?;
            match source {
                OPENAI => openai(&key),
                ANTHROPIC => anthropic(&key),
                OPENROUTER => openrouter(&key),
                _ => deepseek(&key),
            }
        }
    }
}

// ---------------------------------------------------------------- Abonnements

fn command(name: &str, args: &[&str]) -> Result<Command, Failure> {
    let mut command = Command::new(feeds::tool(name).ok_or(Failure::Missing)?);
    command.args(args).current_dir(home());
    Ok(command)
}

/// `claude -p /usage` n'envoie aucun message et ne coûte rien.
/// Sans réglages, extensions ni outils : seulement la réponse à /usage, et aucune trace dans l'historique.
fn claude() -> Answer {
    let command = command("claude", &["-p", "/usage", "--no-session-persistence", "--setting-sources", "", "--strict-mcp-config", "--tools", ""])?;
    let text = feeds::output(command).ok_or(Failure::Silent)?;
    parse_claude(&String::from_utf8_lossy(&text), local_minutes()).ok_or(Failure::Silent)
}

/// Lit « Current session: 3% used · … · resets Dec 23, 4:40pm (Europe/Paris) ». `None` si la réponse a changé de forme.
fn parse_claude(text: &str, now: i64) -> Option<Usage> {
    let window = |(span, name): (Span, &str)| {
        let line = text.lines().find_map(|l| l.trim().strip_prefix(name))?;
        let used = line.split('%').next()?.trim().parse().ok()?;
        // Sans heure de remise à zéro, la fenêtre n'a pas commencé : le chiffre vaut jusqu'au prochain relevé.
        let reset = line.split("resets ").nth(1).and_then(|r| moment(r.split(" (").next()?, now)).unwrap_or(i64::MAX);
        Some(Window { span, used, reset })
    };
    let windows: Vec<Window> = [(Span::Session, "Current session:"), (Span::Week, "Current week (all models):")].into_iter().filter_map(window).collect();
    (!windows.is_empty()).then_some(Usage { windows, money: None })
}

/// Le serveur local de Codex répond sur ses entrées et sorties, puis s'arrête quand on les ferme.
fn chatgpt() -> Answer {
    let hello = format!(r#"{{"method":"initialize","id":0,"params":{{"clientInfo":{{"name":"luciole","title":"Luciole","version":"{}"}}}}}}"#, env!("CARGO_PKG_VERSION"));
    let ask = format!("{hello}\n{}\n{}\n", r#"{"method":"initialized","params":{}}"#, r#"{"method":"account/rateLimits/read","id":1}"#);
    let answer = feeds::talk(command("codex", &["app-server"])?, &ask, |line| line.contains(r#""id":1"#) && json(line).is_some_and(|j| number(&j, "id") == Some(1.0)));
    parse_codex(&answer.ok_or(Failure::Silent)?, to_local)
}

fn parse_codex(line: &str, local: impl Fn(i64) -> i64) -> Answer {
    let answer = json(line).ok_or(Failure::Silent)?;
    if let Some(error) = object(&answer, "error") {
        return Err(if text(&error, "message").is_some_and(|m| m.contains("authentication")) { Failure::Refused } else { Failure::Silent });
    }
    let limits = object(&answer, "result").and_then(|r| object(&r, "rateLimits")).ok_or(Failure::Silent)?;
    let window = |name: &str| {
        let w = object(&limits, name)?;
        let span = number(&w, "windowDurationMins").map_or(Span::Limit, Span::of);
        Some(Window { span, used: percent(number(&w, "usedPercent")?), reset: number(&w, "resetsAt").map_or(i64::MAX, |s| local(s as i64 / 60)) })
    };
    found(["primary", "secondary"].into_iter().filter_map(window).collect())
}

/// Le quota que GitHub donne à ses propres outils ; `gh`, déjà connecté, pose la question.
fn copilot() -> Answer {
    let text = feeds::output(command("gh", &["api", "copilot_internal/user"])?).ok_or(Failure::Silent)?;
    parse_copilot(&String::from_utf8_lossy(&text), to_local)
}

fn parse_copilot(body: &str, local: impl Fn(i64) -> i64) -> Answer {
    let answer = json(body).ok_or(Failure::Silent)?;
    let reset = text(&answer, "quota_reset_date_utc").and_then(|t| instant(&t)).map_or(i64::MAX, local);
    let quotas = object(&answer, "quota_snapshots").ok_or(Failure::Silent)?;
    // Les demandes avancées d'un abonnement payant, sinon les messages de l'offre gratuite.
    let limited = |name: &str| object(&quotas, name).filter(|q| number(q, "entitlement").is_some_and(|n| n > 0.0) && q.GetNamedBoolean(&HSTRING::from("unlimited")) != Ok(true));
    let quota = limited("premium_interactions").or_else(|| limited("chat")).ok_or(Failure::Silent)?;
    found(vec![Window { span: Span::Month, used: percent(100.0 - number(&quota, "percent_remaining").ok_or(Failure::Silent)?), reset }])
}

fn gemini() -> Answer {
    let text = feeds::output(command("agy", &["usage", "--json"])?).ok_or(Failure::Silent)?;
    parse_gemini(&String::from_utf8_lossy(&text), to_local)
}

fn parse_gemini(body: &str, local: impl Fn(i64) -> i64) -> Answer {
    let answer = json(body).ok_or(Failure::Silent)?;
    let groups = object(&answer, "command").and_then(|c| object(&c, "data")).and_then(|d| array(&d, "groups")).ok_or(Failure::Silent)?;
    // Antigravity compte aussi, à part, les modèles d'autres marques.
    let group = groups.iter().find(|g| text(g, "name").is_some_and(|n| n.contains("Gemini"))).ok_or(Failure::Silent)?;
    let window = |bucket: &JsonObject| {
        let span = match text(bucket, "window")?.as_str() {
            "5h" => Span::Session,
            "daily" => Span::Day,
            "weekly" => Span::Week,
            _ => Span::Limit,
        };
        let reset = text(bucket, "reset_time").and_then(|t| instant(&t)).filter(|t| *t > 0).map_or(i64::MAX, &local);
        Some(Window { span, used: percent(100.0 - number(bucket, "remaining_fraction")? * 100.0), reset })
    };
    let mut windows: Vec<Window> = array(group, "buckets").unwrap_or_default().iter().filter_map(window).collect();
    windows.sort_by_key(|w| w.span as usize);
    windows.truncate(2);
    found(windows)
}

// ------------------------------------------------------------------------ API

/// Jamais de redirection : la clé ne part que chez celui qui l'a donnée.
fn ask(host: &str, path: &str, headers: &str) -> Result<JsonObject, Failure> {
    let mut body = Vec::new();
    match http::get_with(host, path, headers, |b| body.extend_from_slice(b)) {
        Ok(200) => json(&String::from_utf8_lossy(&body)).ok_or(Failure::Silent),
        Ok(401 | 403) => Err(Failure::Refused),
        _ => Err(Failure::Silent),
    }
}

fn bearer(key: &str) -> String {
    format!("Authorization: Bearer {key}\r\n")
}

/// Premier jour du mois en temps universel, l'heure des factures : année, mois, et jours depuis 1970.
fn month() -> (i64, i64, i64) {
    let t = unsafe { GetSystemTime() };
    let (y, m) = (i64::from(t.wYear), i64::from(t.wMonth));
    (y, m, agenda::days(y, m, 1))
}

fn openai(key: &str) -> Answer {
    let answer = ask("api.openai.com", &format!("/v1/organization/costs?start_time={}&limit=31", month().2 * 86_400), &bearer(key))?;
    parse_openai(&answer)
}

/// Un montant par jour, en dollars.
fn parse_openai(answer: &JsonObject) -> Answer {
    let days = array(answer, "data").ok_or(Failure::Silent)?;
    let costs = days.iter().flat_map(|d| array(d, "results").unwrap_or_default());
    spent(costs.filter_map(|r| amount(&object(&r, "amount")?, "value")).sum())
}

fn anthropic(key: &str) -> Answer {
    let (y, m, _) = month();
    let from = format!("starting_at={y}-{m:02}-01T00:00:00Z");
    let headers = format!("x-api-key: {key}\r\nanthropic-version: 2026-10-21\r\n");
    let new = ask("api.anthropic.com", &format!("/v1/organizations/analytics/cost?{from}"), &format!("{headers}anthropic-beta: analytics-usage-cost-2026-08-24\r\n"));
    // L'ancien rapport reste là pour les organisations qui n'ont pas encore le nouveau ; il s'arrête à la veille.
    let answer = new.or_else(|_| ask("api.anthropic.com", &format!("/v1/organizations/cost_report?{from}&limit=31"), &headers))?;
    parse_anthropic(&answer)
}

/// Des montants en centimes, écrits en toutes lettres. Une ligne pour le mois, ou une par jour dans l'ancien rapport.
fn parse_anthropic(answer: &JsonObject) -> Answer {
    let rows = array(answer, "data").ok_or(Failure::Silent)?;
    let cents = rows.iter().flat_map(|row| match object(row, "cost") {
        Some(cost) => vec![amount(&cost, "amount")],
        None => array(row, "results").unwrap_or_default().iter().map(|r| amount(r, "amount")).collect(),
    });
    spent(cents.flatten().sum::<f64>() / 100.0)
}

fn openrouter(key: &str) -> Answer {
    let headers = bearer(key);
    let usage = parse_openrouter(&ask("openrouter.ai", "/api/v1/key", &headers)?)?;
    if !usage.windows.is_empty() {
        return Ok(usage);
    }
    // Une clé sans plafond : le solde du compte dit mieux où on en est que la dépense du mois.
    let credits = ask("openrouter.ai", "/api/v1/credits", &headers).ok().and_then(|c| object(&c, "data"));
    let left = credits.and_then(|c| Some(number(&c, "total_credits")? - number(&c, "total_usage")?));
    Ok(left.map_or(usage, |amount| Usage { windows: Vec::new(), money: Some(Money { amount, left: true, sign: '$' }) }))
}

fn parse_openrouter(answer: &JsonObject) -> Answer {
    let data = object(answer, "data").ok_or(Failure::Silent)?;
    if let (Some(limit), Some(left)) = (number(&data, "limit").filter(|l| *l > 0.0), number(&data, "limit_remaining")) {
        let span = match text(&data, "limit_reset").as_deref() {
            Some("daily") => Span::Day,
            Some("weekly") => Span::Week,
            Some("monthly") => Span::Month,
            _ => Span::Limit,
        };
        let window = Window { span, used: percent(100.0 - left / limit * 100.0), reset: i64::MAX };
        return Ok(Usage { windows: vec![window], money: Some(Money { amount: left, left: true, sign: '$' }) });
    }
    spent(number(&data, "usage_monthly").ok_or(Failure::Silent)?)
}

fn deepseek(key: &str) -> Answer {
    parse_deepseek(&ask("api.deepseek.com", "/user/balance", &bearer(key))?)
}

fn parse_deepseek(answer: &JsonObject) -> Answer {
    let balances: Vec<Money> = array(answer, "balance_infos").ok_or(Failure::Silent)?.iter().filter_map(|b| Some(Money { amount: amount(b, "total_balance")?, left: true, sign: if text(b, "currency")? == "CNY" { '¥' } else { '$' } })).collect();
    let money = balances.iter().find(|m| m.amount != 0.0).or(balances.first()).copied();
    Ok(Usage { windows: Vec::new(), money: Some(money.ok_or(Failure::Silent)?) })
}

// ---------------------------------------------------------------------- Clés

/// Un texte copié pendant qu'on attend la clé de cette API. `None` : ce n'est pas une clé. `Err` : une clé, mais pas la bonne.
pub fn copied_key(source: usize, text: &str) -> Option<Result<String, ()>> {
    let key = text.trim();
    if !key.starts_with("sk-") || !(20..300).contains(&key.len()) || !key.chars().all(|c| c.is_ascii_graphic()) {
        return None;
    }
    let one_of = |starts: &[&str]| starts.iter().any(|s| key.starts_with(s));
    let good = match source {
        OPENAI => !one_of(&["sk-ant-", "sk-or-", "sk-proj-", "sk-svcacct-"]),
        ANTHROPIC => one_of(&["sk-ant-admin", "sk-ant-api01-"]),
        OPENROUTER => one_of(&["sk-or-"]),
        _ => !one_of(&["sk-ant-", "sk-or-", "sk-proj-", "sk-svcacct-", "sk-admin-"]),
    };
    Some(if good { Ok(key.to_owned()) } else { Err(()) })
}

/// Clés enregistrées, encore chiffrées.
fn key_lines() -> Vec<(usize, String)> {
    let text = std::fs::read_to_string(data_dir().join("cles.txt")).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once(" = ")).filter_map(|(name, secret)| Some((SOURCES.iter().position(|s| s.name == name)?, secret.to_owned()))).collect()
}

fn key(source: usize) -> Option<String> {
    let (_, secret) = key_lines().into_iter().find(|(s, _)| *s == source)?;
    let bytes: Option<Vec<u8>> = (0..secret.len() / 2).map(|i| u8::from_str_radix(secret.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
    String::from_utf8(protect(&bytes?, false)?).ok().filter(|k| k.chars().all(|c| c.is_ascii_graphic()))
}

/// Enregistre la clé d'une API à la place de l'ancienne, ou l'oublie.
pub fn save_key(source: usize, key: Option<&str>) -> bool {
    let mut lines = key_lines();
    lines.retain(|(s, _)| *s != source);
    if let Some(key) = key {
        let Some(secret) = protect(key.as_bytes(), true) else { return false };
        lines.push((source, secret.iter().map(|b| format!("{b:02x}")).collect()));
    }
    let text: String = lines.iter().map(|(s, secret)| format!("{} = {secret}\n", SOURCES[*s].name)).collect();
    std::fs::create_dir_all(data_dir()).and_then(|()| std::fs::write(data_dir().join("cles.txt"), text)).is_ok()
}

/// Chiffre ou déchiffre avec la protection de Windows : seule la session de cet utilisateur, sur ce PC, peut relire.
fn protect(data: &[u8], hide: bool) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as _ };
    let mut to = CRYPT_INTEGER_BLOB::default();
    unsafe {
        match hide {
            true => CryptProtectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?,
            false => CryptUnprotectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?,
        }
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        _ = LocalFree(Some(HLOCAL(to.pbData as _)));
        Some(out)
    }
}

// ------------------------------------------------------------------- Lecture

fn json(text: &str) -> Option<JsonObject> {
    JsonObject::Parse(&HSTRING::from(text)).ok()
}

fn object(o: &JsonObject, key: &str) -> Option<JsonObject> {
    o.GetNamedObject(&HSTRING::from(key)).ok()
}

fn array(o: &JsonObject, key: &str) -> Option<Vec<JsonObject>> {
    let list: JsonArray = o.GetNamedArray(&HSTRING::from(key)).ok()?;
    Some(list.into_iter().filter_map(|v| v.GetObject().ok()).collect())
}

fn number(o: &JsonObject, key: &str) -> Option<f64> {
    o.GetNamedNumber(&HSTRING::from(key)).ok()
}

fn text(o: &JsonObject, key: &str) -> Option<String> {
    o.GetNamedString(&HSTRING::from(key)).ok().map(|s| s.to_string_lossy())
}

/// Un montant, écrit comme un nombre ou en toutes lettres.
fn amount(o: &JsonObject, key: &str) -> Option<f64> {
    number(o, key).or_else(|| text(o, key)?.parse().ok()).filter(|n| n.is_finite())
}

fn percent(p: f64) -> u32 {
    p.round().clamp(0.0, 100.0) as u32
}

fn found(windows: Vec<Window>) -> Answer {
    if windows.is_empty() { Err(Failure::Silent) } else { Ok(Usage { windows, money: None }) }
}

fn spent(amount: f64) -> Answer {
    Ok(Usage { windows: Vec::new(), money: Some(Money { amount, left: false, sign: '$' }) })
}

/// « 2026-12-24T18:40:27Z » en minutes depuis 1970, en temps universel.
fn instant(s: &str) -> Option<i64> {
    let part = |from: usize, to: usize| s.get(from..to)?.parse::<i64>().ok();
    Some(agenda::days(part(0, 4)?, part(5, 7)?, part(8, 10)?) * 1440 + part(11, 13)? * 60 + part(14, 16)?)
}

fn to_local(minutes: i64) -> i64 {
    feeds::to_local("UTC", minutes)
}

/// « Dec 23, 4:40pm », « Dec 24, 4am » ou « 4:40pm », dans l'année qui tombe le plus près de maintenant.
fn moment(s: &str, now: i64) -> Option<i64> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (day, time) = s.trim().rsplit_once(", ").map_or((None, s.trim()), |(d, t)| (Some(d), t));
    let (clock, afternoon) = time.strip_suffix("pm").map(|t| (t, true)).or_else(|| time.strip_suffix("am").map(|t| (t, false)))?;
    let (h, m) = clock.split_once(':').unwrap_or((clock, "0"));
    let minutes = (h.trim().parse::<i64>().ok()? % 12 + if afternoon { 12 } else { 0 }) * 60 + m.parse::<i64>().ok()?;
    let today = now.div_euclid(1440);
    let Some((month, d)) = day.and_then(|d| d.split_once(' ')) else {
        let at = today * 1440 + minutes;
        return Some(if at < now { at + 1440 } else { at });
    };
    let month = MONTHS.iter().position(|m| month.starts_with(m))? as i64 + 1;
    let d = d.trim().parse().ok()?;
    let year = agenda::date(today).0;
    (year - 1..=year + 1).map(|y| agenda::days(y, month, d) * 1440 + minutes).min_by_key(|t| (t - now).abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i64, m: i64, d: i64, h: i64, min: i64) -> i64 {
        agenda::days(y, m, d) * 1440 + h * 60 + min
    }

    fn w(span: Span, used: u32, reset: i64) -> Window {
        Window { span, used, reset }
    }

    fn money(answer: Answer) -> Money {
        answer.unwrap().money.unwrap()
    }

    #[test]
    fn reponse_de_claude_code() {
        let now = at(2026, 12, 23, 12, 47);
        let text = "You are currently using your subscription\n\nCurrent session: 3% used · 1h 7m of 5h · resets Dec 23, 4:40pm (Europe/Paris)\nCurrent week (all models): 41% used · day 7 of 7 · resets Dec 24, 4am (Europe/Paris)\nCurrent week (Fable): 9% used · resets Dec 24, 4am (Europe/Paris)\n";
        assert_eq!(parse_claude(text, now).unwrap().windows, [w(Span::Session, 3, at(2026, 12, 23, 16, 40)), w(Span::Week, 41, at(2026, 12, 24, 4, 0))]);
        assert_eq!(parse_claude("Current session: 0% used\n", now).unwrap().windows, [w(Span::Session, 0, i64::MAX)]);
        assert_eq!(parse_claude("Unknown command: /usage", now), None);
    }

    /// La réponse sans compte est celle de Codex 0.180 ; l'autre suit les types publiés avec lui.
    #[test]
    fn reponse_de_codex() {
        let line = r#"{"id":1,"result":{"ordinaryUsageAllowed":true,"rateLimits":{"limitId":"codex","limitName":null,"primary":{"usedPercent":25,"windowDurationMins":300,"resetsAt":1798050600},"secondary":{"usedPercent":61.4,"windowDurationMins":10080,"resetsAt":null},"credits":null,"planType":"plus"},"rateLimitsByLimitId":null}}"#;
        assert_eq!(parse_codex(line, |m| m + 60).unwrap().windows, [w(Span::Session, 25, 1798050600 / 60 + 60), w(Span::Week, 61, i64::MAX)]);
        assert_eq!(parse_codex(r#"{"error":{"code":-32600,"message":"codex account authentication required to read rate limits"},"id":1}"#, |m| m), Err(Failure::Refused));
        assert_eq!(parse_codex(r#"{"id":1,"result":{"rateLimits":{"primary":null,"secondary":null}}}"#, |m| m), Err(Failure::Silent));
        assert_eq!(parse_codex("bonjour", |m| m), Err(Failure::Silent));
    }

    #[test]
    fn reponse_de_copilot() {
        let quota = |n: u32, left: f32, unlimited: bool| format!(r#"{{"entitlement":{n},"percent_remaining":{left:.1},"unlimited":{unlimited}}}"#);
        let body = |chat: String, premium: String| format!(r#"{{"quota_snapshots":{{"chat":{chat},"premium_interactions":{premium}}},"quota_reset_date_utc":"2027-01-01T00:00:00.000Z"}}"#);
        let reset = at(2027, 1, 1, 0, 0);
        assert_eq!(parse_copilot(&body(quota(200, 90.0, false), quota(0, 0.0, false)), |m| m).unwrap().windows, [w(Span::Month, 10, reset)]);
        assert_eq!(parse_copilot(&body(quota(0, 100.0, true), quota(300, 25.4, false)), |m| m).unwrap().windows, [w(Span::Month, 75, reset)]);
        assert_eq!(parse_copilot(r#"{"message":"Not Found"}"#, |m| m), Err(Failure::Silent));
    }

    #[test]
    fn reponse_d_antigravity() {
        let body = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[
            {"name":"Claude and GPT models","buckets":[{"window":"weekly","remaining_fraction":0.1}]},
            {"name":"Gemini Models","buckets":[{"window":"weekly","remaining_fraction":0.86,"reset_time":"2026-09-17T18:40:27Z"},{"window":"5h","remaining_fraction":0.95,"reset_time":"2026-09-13T03:48:04Z"}]}]}}}"#;
        assert_eq!(parse_gemini(body, |m| m).unwrap().windows, [w(Span::Session, 5, at(2026, 9, 13, 3, 48)), w(Span::Week, 14, at(2026, 9, 17, 18, 40))]);
        assert_eq!(parse_gemini(r#"{"status":"ERROR"}"#, |m| m), Err(Failure::Silent));
    }

    /// Exemples tirés des documentations d'OpenAI, d'Anthropic, d'OpenRouter et de DeepSeek.
    #[test]
    fn reponses_des_api() {
        let j = |s: &str| json(s).unwrap();
        let day = r#"{"object":"bucket","results":[{"amount":{"value":0.5,"currency":"usd"}},{"amount":{"value":"0.25","currency":"usd"}}]}"#;
        assert_eq!(money(parse_openai(&j(&format!(r#"{{"data":[{day},{{"results":[]}},{day}],"has_more":false}}"#)))), Money { amount: 1.5, left: false, sign: '$' });
        assert_eq!(parse_openai(&j(r#"{"error":{}}"#)), Err(Failure::Silent));
        assert_eq!(money(parse_anthropic(&j(r#"{"data":[{"cost":{"amount":"41280.000000","currency":"USD"},"group":null}]}"#))).amount, 412.8);
        assert_eq!(money(parse_anthropic(&j(r#"{"data":[{"results":[{"amount":"123.5"},{"amount":"76.5"}]},{"results":[]}]}"#))).amount, 2.0);
        assert_eq!(money(parse_anthropic(&j(r#"{"data":[]}"#))).amount, 0.0);
        let capped = parse_openrouter(&j(r#"{"data":{"limit":100,"limit_remaining":74.5,"limit_reset":"monthly","usage_monthly":25.5}}"#)).unwrap();
        assert_eq!((capped.windows, capped.money), (vec![w(Span::Month, 26, i64::MAX)], Some(Money { amount: 74.5, left: true, sign: '$' })));
        assert_eq!(money(parse_openrouter(&j(r#"{"data":{"limit":null,"limit_remaining":null,"usage_monthly":25.5}}"#))), Money { amount: 25.5, left: false, sign: '$' });
        assert_eq!(money(parse_deepseek(&j(r#"{"is_available":true,"balance_infos":[{"currency":"USD","total_balance":"0.00"},{"currency":"CNY","total_balance":"110.00"}]}"#))), Money { amount: 110.0, left: true, sign: '¥' });
    }

    #[test]
    fn cles_copiees() {
        let long = |start: &str| format!(" {start}{}\r\n", "a1".repeat(20));
        for (source, start) in [(OPENAI, "sk-admin-"), (ANTHROPIC, "sk-ant-admin01-"), (OPENROUTER, "sk-or-v1-"), (DEEPSEEK, "sk-")] {
            assert_eq!(copied_key(source, &long(start)), Some(Ok(long(start).trim().to_owned())));
        }
        for (source, start) in [(OPENAI, "sk-proj-"), (OPENAI, "sk-ant-admin01-"), (ANTHROPIC, "sk-ant-api03-"), (ANTHROPIC, "sk-"), (OPENROUTER, "sk-"), (DEEPSEEK, "sk-or-v1-")] {
            assert_eq!(copied_key(source, &long(start)), Some(Err(())), "{start}");
        }
        assert_eq!(["bonjour", "sk-court", "sk-avec une espace au milieu du texte"].map(|t| copied_key(OPENAI, t)), [None, None, None]);
    }

    #[test]
    fn cle_chiffree() {
        let secret = protect(b"sk-un-essai", true).unwrap();
        assert!(!secret.windows(5).any(|w| w == b"essai"));
        assert_eq!(protect(&secret, false).unwrap(), b"sk-un-essai");
        assert_eq!(protect(b"n'importe quoi", false), None);
    }

    #[test]
    fn releves_gardes() {
        let mut all = [const { None }; COUNT];
        all[CLAUDE] = Some(Usage { windows: vec![w(Span::Session, 42, 29_700_000), w(Span::Week, 61, i64::MAX)], money: None });
        all[OPENROUTER] = Some(Usage { windows: vec![w(Span::Limit, 26, i64::MAX)], money: Some(Money { amount: 74.5, left: true, sign: '$' }) });
        all[DEEPSEEK] = Some(Usage { windows: vec![], money: Some(Money { amount: -1.25, left: true, sign: '¥' }) });
        assert_eq!(parse_saved(&write_saved(&all.each_ref().map(Option::as_ref))), all);
        assert_eq!(parse_saved("42 100 61 500\nInconnue | 1 2 3\nClaude | 9 9 9 | x\n"), [const { None }; COUNT]);
    }

    #[test]
    fn ia_montrees() {
        let mut states = [const { State { usage: None, failure: None } }; COUNT];
        let names = |states: &States, asleep: &Asleep| shown(states, asleep).iter().map(|(i, _)| SOURCES[*i].name).collect::<Vec<_>>();
        assert_eq!(names(&states, &Asleep::default()).len(), COUNT - 1);
        states.iter_mut().for_each(|s| s.receive(Err(Failure::Missing)));
        assert!(names(&states, &Asleep::default()).is_empty());
        states[CLAUDE].receive(Ok(Usage { windows: vec![w(Span::Session, 42, 0)], money: None }));
        states[CLAUDE].receive(Err(Failure::Silent));
        assert!(states[CLAUDE].usage.is_some());
        states[CHATGPT].receive(Err(Failure::Refused));
        states[OPENAI].receive(Err(Failure::Refused));
        assert_eq!(names(&states, &Asleep::default()), ["Claude", "OpenAI"]);
        assert_eq!(names(&states, &Asleep([true; COUNT])), [""; 0]);
    }

    #[test]
    fn dates() {
        let now = at(2026, 12, 31, 23, 0);
        assert_eq!(moment("Jan 1, 12:30am", now), Some(at(2027, 1, 1, 0, 30)));
        assert_eq!(moment("12pm", now), Some(at(2027, 1, 1, 12, 0)));
        assert_eq!(moment("11:59pm", now), Some(at(2026, 12, 31, 23, 59)));
        assert_eq!(moment("bientôt", now), None);
        assert_eq!(instant("2027-01-01T00:30:00.000Z"), Some(at(2027, 1, 1, 0, 30)));
        assert_eq!(instant("demain"), None);
    }

    /// Une fausse clé, chez les vraies API : chacune doit la refuser. `cargo test -- --ignored --nocapture fausses_cles`.
    #[test]
    #[ignore]
    fn fausses_cles() {
        for (name, read, key) in [("OpenAI", openai as fn(&str) -> Answer, "sk-admin-essai"), ("Anthropic", anthropic, "sk-ant-admin01-essai"), ("OpenRouter", openrouter, "sk-or-v1-essai"), ("DeepSeek", deepseek, "sk-essai")] {
            println!("{name} : {:?}", read(key));
            assert_eq!(read(key), Err(Failure::Refused), "{name}");
        }
    }

    /// Les vrais outils de ce PC : `cargo test -- --ignored --nocapture vrais_outils`.
    #[test]
    #[ignore]
    fn vrais_outils() {
        for (i, source) in SOURCES.iter().enumerate() {
            let start = std::time::Instant::now();
            println!("{} : {:?} en {:?}", source.name, read(i), start.elapsed());
        }
    }
}
