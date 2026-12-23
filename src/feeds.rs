//! Météo, GitHub, agenda et notifications, dans un seul fil qui dort entre deux relevés.

use std::cell::{OnceCell, RefCell};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use windows::Data::Json::JsonObject;
use windows::Globalization::Calendar;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus as Access};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Time::{DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx, TzSpecificLocalTimeToSystemTimeEx};
use windows::core::{HSTRING, Result, h};

use crate::agenda;
use crate::apps::{self, Names};
use crate::draw::Logo;
use crate::cards::{Agenda, GitHub, Group, HOURS, Sky, WEEKS, Weather};
use crate::origin::Store;
use crate::settings::{City, Settings};
use crate::panel::GENERAL;
use crate::usage::Failure;
use crate::{AGENDA, AI, GITHUB, NOTIFICATIONS, News, WEATHER, data_dir, http, local_minutes, update, usage};

/// Sans console, et après tout le reste.
const QUIET: u32 = 0x0800_0000 | 0x0000_4000; // CREATE_NO_WINDOW, BELOW_NORMAL_PRIORITY_CLASS

pub enum Ask {
    /// Tout relire, par exemple au réveil du PC.
    Everything,
    /// Relire une seule carte.
    Refresh(usize),
    /// Relire une IA, ou toutes celles qui n'ont pas répondu.
    Ai(Option<usize>),
    Settings(Settings),
    Notifications,
    /// Applications à proposer dans les paramètres.
    Apps,
    /// Retire des notifications du centre de Windows, comme un clic dessus.
    Dismiss(Vec<u32>),
}

/// Un relevé périodique. En cas d'échec on réessaie vite, puis de moins en moins souvent.
struct Task {
    card: usize,
    /// L'IA lue par ce relevé, pour la carte du même nom.
    source: Option<usize>,
    run: Box<dyn FnMut(&Settings) -> Option<News>>,
    every: u64,
    due: Instant,
    failures: u32,
}

pub fn start(settings: Settings, publish: impl Fn(News) + Send + 'static) -> Sender<Ask> {
    let (tx, rx) = channel();
    std::thread::Builder::new().stack_size(256 * 1024).spawn(move || run(rx, settings, publish)).expect("fil des relevés");
    tx
}

fn run(rx: Receiver<Ask>, mut settings: Settings, publish: impl Fn(News)) {
    unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
    let now = Instant::now();
    let task = |card, run, every: u64, wait| Task { card, source: None, run, every: every * 60, due: now + Duration::from_secs(wait), failures: 0 };
    // GitHub et les IA lancent un autre programme : ils laissent d'abord Windows finir de démarrer.
    let mut tasks = vec![task(AGENDA, read_agenda(), 15, 0), task(WEATHER, Box::new(read_weather), 30, 0), task(GITHUB, Box::new(read_github), 30, 5), task(GENERAL, Box::new(|_| read_update()), 2 * 60, 60)];
    tasks.extend((0..usage::COUNT).map(|i| Task { source: Some(i), ..task(AI, read_ai(i), usage::every(i), 10) }));
    // Une carte cachée, une IA éteinte ou une météo sans ville ne coûtent rien : leur relevé attend.
    let off = |s: &Settings, t: &Task| s.hidden.get(t.card) == Some(&true) || t.card == WEATHER && s.city.is_none() || t.source.is_some_and(|i| s.asleep.0[i]);
    let listen = || UserNotificationListener::Current().ok().filter(|l| l.RequestAccessAsync().and_then(|op| op.join()).is_ok_and(|a| a == Access::Allowed));
    let mut listener = None;
    let names = RefCell::new(Names::default());
    let notifications = |listener: &mut Option<UserNotificationListener>, settings: &Settings| {
        if settings.hidden[NOTIFICATIONS] {
            return;
        }
        // L'accès a pu être donné entre-temps dans les réglages de Windows.
        if listener.is_none() {
            *listener = listen();
        }
        publish(match listener.as_ref().and_then(|l| read_notifications(l, &mut names.borrow_mut()).ok()) {
            Some(mut groups) => {
                groups.retain(|g| !settings.muted.iter().any(|m| *m == g.name || Some(m) == g.from.as_ref()));
                News::Notifications(groups)
            }
            None => News::Failed(NOTIFICATIONS),
        });
    };
    notifications(&mut listener, &settings);

    loop {
        for task in &mut tasks {
            if task.due > Instant::now() || off(&settings, task) {
                continue;
            }
            let news = (task.run)(&settings);
            let (failed, wait) = match &news {
                None | Some(News::Usage(_, Err(Failure::Silent))) => (true, (30 << task.failures.min(6)).min(task.every)),
                // Pas connecté : rien ne changera tout seul, et le guide relance le relevé.
                Some(News::Usage(_, Err(Failure::Refused))) => (true, 2 * 3600),
                Some(News::Usage(_, Err(Failure::Missing))) => (true, task.every),
                _ => (false, task.every),
            };
            task.failures = if failed { task.failures + 1 } else { 0 };
            task.due = Instant::now() + Duration::from_secs(wait);
            publish(news.unwrap_or(News::Failed(task.card)));
        }
        let next = tasks.iter().filter(|t| !off(&settings, t)).map(|t| t.due).min().unwrap_or_else(|| Instant::now() + Duration::from_secs(86_400));
        match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Ask::Everything) => {
                tasks.iter_mut().for_each(|t| (t.due, t.failures) = (Instant::now(), 0));
                notifications(&mut listener, &settings);
            }
            Ok(Ask::Refresh(card)) => tasks.iter_mut().filter(|t| t.card == card).for_each(|t| (t.due, t.failures) = (Instant::now(), 0)),
            Ok(Ask::Ai(which)) => tasks.iter_mut().filter(|t| t.card == AI && which.map_or(t.failures > 0, |i| t.source == Some(i))).for_each(|t| (t.due, t.failures) = (Instant::now(), 0)),
            Ok(Ask::Settings(new)) => {
                let changed = [(WEATHER, new.city != settings.city), (GITHUB, new.github != settings.github)];
                tasks.iter_mut().filter(|t| changed.contains(&(t.card, true))).for_each(|t| (t.due, t.failures) = (Instant::now(), 0));
                settings = new;
                notifications(&mut listener, &settings);
            }
            Ok(Ask::Notifications) => notifications(&mut listener, &settings),
            Ok(Ask::Apps) => publish(News::Apps(names.borrow_mut().list())),
            Ok(Ask::Dismiss(ids)) => {
                if let Some(l) = &listener {
                    ids.iter().for_each(|id| _ = l.RemoveNotification(*id));
                }
                notifications(&mut listener, &settings);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Sortie d'un programme discret, arrêté d'office s'il dépasse trente secondes.
pub fn output(mut command: Command) -> Option<Vec<u8>> {
    let mut child = command.stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped()).creation_flags(QUIET).spawn().ok()?;
    let mut pipe = child.stdout.take()?;
    let (finished, waiting) = channel::<()>();
    let guard = std::thread::spawn(move || {
        if waiting.recv_timeout(Duration::from_secs(30)) == Err(RecvTimeoutError::Timeout) {
            _ = child.kill();
        }
        child.wait()
    });
    let mut out = Vec::new();
    let read = pipe.read_to_end(&mut out);
    drop(finished);
    (guard.join().ok()?.ok()?.success() && read.is_ok()).then_some(out)
}

/// Pose des questions à un programme qui répond ligne par ligne, et renvoie la première ligne attendue.
/// Il s'arrête de lui-même quand son entrée se ferme : après la réponse, ou au bout de trente secondes.
pub fn talk(mut command: Command, ask: &str, wanted: impl Fn(&str) -> bool) -> Option<String> {
    let mut child = command.stdin(Stdio::piped()).stderr(Stdio::null()).stdout(Stdio::piped()).creation_flags(QUIET).spawn().ok()?;
    let (mut input, output) = (child.stdin.take()?, child.stdout.take()?);
    let sent = input.write_all(ask.as_bytes()).and_then(|()| input.flush());
    let (finished, waiting) = channel::<()>();
    let guard = std::thread::spawn(move || {
        _ = waiting.recv_timeout(Duration::from_secs(30));
        drop(input);
        for _ in 0..30 {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        _ = child.kill();
        _ = child.wait();
    });
    let answer = sent.ok().and_then(|()| BufReader::new(output).split(b'\n').map_while(std::io::Result::ok).map(|line| String::from_utf8_lossy(line.trim_ascii_end()).into_owned()).find(|line| wanted(line)));
    drop(finished);
    _ = guard.join();
    answer
}

/// Une IA dont le programme n'a pas servi depuis le dernier relevé n'est relue que toutes les deux heures :
/// l'usage peut aussi venir du site ou d'un autre appareil.
fn read_ai(source: usize) -> Box<dyn FnMut(&Settings) -> Option<News>> {
    let (mut seen, mut skipped, mut last) = (None, 0, None);
    Box::new(move |_| {
        let answer = match &last {
            Some(usage) if seen.is_some() && seen == usage::activity(source) && skipped < 7 => {
                skipped += 1;
                Ok(usage::Usage::clone(usage))
            }
            _ => {
                let answer = usage::read(source);
                (seen, skipped, last) = (usage::activity(source), 0, answer.clone().ok());
                answer
            }
        };
        Some(News::Usage(source, answer))
    })
}

fn fetch_json(host: &str, path: &str) -> Option<JsonObject> {
    let mut body = Vec::new();
    let status = http::get(host, path, |b| body.extend_from_slice(b)).ok()?;
    if status != 200 {
        return None;
    }
    JsonObject::Parse(&HSTRING::from(String::from_utf8_lossy(&body).as_ref())).ok()
}

/// Libellé et dessin pour un code météo de l'OMM.
fn sky(code: i32, night: bool) -> (Sky, &'static str) {
    match code {
        0 => (Sky::Clear, if night { "Ciel clair" } else { "Grand soleil" }),
        1 => (Sky::Clear, "Peu nuageux"),
        2 => (Sky::Partly, "Éclaircies"),
        45 | 48 => (Sky::Fog, "Brouillard"),
        51..=57 => (Sky::Rain, "Bruine"),
        61..=65 => (Sky::Rain, "Pluie"),
        66 | 67 => (Sky::Rain, "Pluie verglaçante"),
        71..=77 => (Sky::Snow, "Neige"),
        80..=82 => (Sky::Rain, "Averses"),
        85 | 86 => (Sky::Snow, "Averses de neige"),
        95..=99 => (Sky::Storm, "Orage"),
        _ => (Sky::Cloud, "Couvert"),
    }
}

/// `codes` : une valeur par heure à partir de l'heure en cours (`hour`).
fn outlook(current: i32, codes: &[i32], hour: i64) -> String {
    let wet = |c: i32| c >= 51;
    let later = codes.iter().enumerate().skip(1).find(|(_, c)| wet(**c) != wet(current));
    match later {
        Some((i, _)) if wet(current) => format!("sec dès {} h", (hour + i as i64) % 24),
        None if wet(current) => "jusqu’à demain".into(),
        Some((i, c)) => {
            let what = match sky(*c, false).0 {
                Sky::Snow => "neige",
                Sky::Storm => "orage",
                _ => "pluie",
            };
            format!("{what} à {} h", (hour + i as i64) % 24)
        }
        None => "pas de pluie prévue".into(),
    }
}

/// Villes dont le nom ressemble à `name`, les plus grandes d'abord. `None` si le service ne répond pas.
pub fn cities(name: &str) -> Option<Vec<City>> {
    let name: String = name.trim().bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let json = fetch_json("geocoding-api.open-meteo.com", &format!("/v1/search?name={name}&count=4&language=fr&format=json"))?;
    let Ok(list) = json.GetNamedArray(h!("results")) else { return Some(Vec::new()) };
    let city = |i| {
        let c = list.GetObjectAt(i).ok()?;
        let text = |key: &HSTRING| c.GetNamedString(key).ok().map(|s| s.to_string_lossy()).filter(|s| !s.is_empty());
        let name = text(h!("name"))?;
        let mut region: Vec<String> = [text(h!("admin2")).or_else(|| text(h!("admin1"))), text(h!("country"))].into_iter().flatten().collect();
        region.dedup();
        Some(City { name, region: region.join(", "), latitude: c.GetNamedNumber(h!("latitude")).ok()?, longitude: c.GetNamedNumber(h!("longitude")).ok()? })
    };
    Some((0..list.Size().ok()?).filter_map(city).collect())
}

fn read_update() -> Option<News> {
    _ = std::fs::remove_file(update::file()); // laissé par la mise à jour précédente
    update::check().map(News::Update)
}

fn read_weather(settings: &Settings) -> Option<News> {
    let City { latitude, longitude, .. } = settings.city.as_ref()?;
    let path = format!("/v1/forecast?latitude={latitude:.2}&longitude={longitude:.2}&current=temperature_2m,weather_code,is_day&hourly=weather_code,temperature_2m&forecast_hours={HOURS}&timezone=auto");
    let json = fetch_json("api.open-meteo.com", &path)?;
    let now = json.GetNamedObject(h!("current")).ok()?;
    let number = |key: &HSTRING| now.GetNamedNumber(key).ok();
    let code = number(h!("weather_code"))? as i32;
    let night = number(h!("is_day"))? == 0.0;
    let hourly = json.GetNamedObject(h!("hourly")).ok()?;
    let list = |key: &HSTRING| -> Option<Vec<i32>> {
        let list = hourly.GetNamedArray(key).ok()?;
        Some((0..list.Size().ok()?).filter_map(|i| list.GetNumberAt(i).ok()).map(|v| v.round() as i32).collect())
    };
    let codes = list(h!("weather_code"))?;
    let hours = list(h!("temperature_2m"))?.into_iter().zip(codes.iter().map(|c| *c >= 51)).collect();
    let from = local_minutes() / 60 % 24;
    let (sky, label) = sky(code, night);
    Some(News::Weather(Weather { degrees: number(h!("temperature_2m"))?.round() as i32, night, sky, label, next: outlook(code, &codes, from), from, hours }))
}

/// Emplacement d'un outil en ligne de commande, dans le PATH ou là où il s'installe d'habitude.
pub fn tool(name: &str) -> Option<PathBuf> {
    let known = [("ProgramFiles", "GitHub CLI"), ("USERPROFILE", ".local\\bin"), ("APPDATA", "npm"), ("LOCALAPPDATA", "Programs\\OpenAI\\Codex\\bin"), ("LOCALAPPDATA", "agy\\bin")].into_iter().filter_map(|(var, folder)| Some(PathBuf::from(std::env::var_os(var)?).join(folder)));
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).chain(known).flat_map(|folder| ["exe", "cmd"].map(|kind| folder.join(name).with_extension(kind))).find(|file| file.is_file())
}

/// Passe par `gh`, déjà connecté : aucun jeton ne transite par ce programme.
fn read_github(settings: &Settings) -> Option<News> {
    const FIELDS: &str = "login contributionsCollection{contributionCalendar{weeks{contributionDays{contributionCount contributionLevel weekday}}}}";
    let mut gh = Command::new(tool("gh")?);
    gh.args(["api", "graphql", "-f"]);
    let who = if settings.github.is_empty() {
        gh.arg(format!("query={{viewer{{{FIELDS}}}}}"));
        h!("viewer")
    } else {
        gh.arg(format!("query=query($login:String!){{user(login:$login){{{FIELDS}}}}}")).args(["-f", &format!("login={}", settings.github)]);
        h!("user")
    };
    let json = JsonObject::Parse(&HSTRING::from(String::from_utf8_lossy(&output(gh)?).as_ref())).ok()?;
    let mut node = json.GetNamedObject(h!("data")).ok()?.GetNamedObject(who).ok()?;
    let login = node.GetNamedString(h!("login")).ok()?.to_string_lossy();
    for key in [h!("contributionsCollection"), h!("contributionCalendar")] {
        node = node.GetNamedObject(key).ok()?;
    }
    // GitHub range ses semaines du dimanche au samedi : on remet tout à plat pour les couper au lundi.
    let mut days = Vec::new();
    for week in node.GetNamedArray(h!("weeks")).ok()? {
        for day in week.GetObject().ok()?.GetNamedArray(h!("contributionDays")).ok()? {
            let day = day.GetObject().ok()?;
            let level = match day.GetNamedString(h!("contributionLevel")).ok()?.to_string_lossy().as_str() {
                "FIRST_QUARTILE" => 1,
                "SECOND_QUARTILE" => 2,
                "THIRD_QUARTILE" => 3,
                "FOURTH_QUARTILE" => 4,
                _ => 0,
            };
            days.push((day.GetNamedNumber(h!("contributionCount")).ok()? as u32, level, day.GetNamedNumber(h!("weekday")).ok()? as usize));
        }
    }
    let &(today, _, weekday) = days.last()?; // 0 = dimanche
    let shown = (WEEKS - 1) * 7 + (weekday + 6) % 7 + 1;
    Some(News::GitHub(GitHub { levels: days.iter().skip(days.len().saturating_sub(shown)).map(|d| d.1).collect(), today, login }))
}

/// Service d'un lien iCal, et le lien prêt à lire. Outlook propose deux liens voisins : la page web est ramenée au fichier.
pub fn calendar_link(text: &str) -> Option<(&'static str, String)> {
    let link = text.trim();
    let (host, path) = link.strip_prefix("https://")?.split_once('/')?;
    if link.len() > 600 || !link.chars().all(|c| c.is_ascii_graphic()) {
        return None;
    }
    match host {
        "calendar.google.com" if path.starts_with("calendar/ical/") && path.ends_with(".ics") => Some(("Google", link.to_owned())),
        "outlook.office365.com" | "outlook.office.com" | "outlook.live.com" if path.contains("calendar/") => {
            let stem = link.strip_suffix(".ics").or_else(|| link.strip_suffix(".html"))?;
            Some(("Outlook", format!("{stem}.ics")))
        }
        _ => None,
    }
}

/// Un texte copié qui vient bien d'un agenda, mais n'est pas le lien à relier : l'adresse de la page, le code à intégrer…
pub fn wrong_link(text: &str) -> bool {
    ["https://calendar.google.com/", "https://outlook.office", "https://outlook.live.com/"].iter().any(|host| text.contains(host)) && calendar_link(text).is_none()
}

/// Liens enregistrés, un par ligne et un seul par service.
pub fn saved_links() -> Vec<(&'static str, String)> {
    std::fs::read_to_string(data_dir().join("agenda.txt")).unwrap_or_default().lines().filter_map(calendar_link).collect()
}

/// Ajoute un lien, à la place de celui du même service s'il y en avait un.
pub fn save_link(new: (&'static str, String)) -> std::io::Result<()> {
    let mut links = saved_links();
    links.retain(|(service, _)| *service != new.0);
    links.push(new);
    write_links(links)
}

pub fn remove_link(service: &str) -> std::io::Result<()> {
    write_links(saved_links().into_iter().filter(|(s, _)| *s != service).collect())
}

fn write_links(links: Vec<(&'static str, String)>) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir())?;
    std::fs::write(data_dir().join("agenda.txt"), links.into_iter().map(|(_, link)| link).collect::<Vec<_>>().join("\n"))
}

/// Page web de l'agenda désigné par un lien.
pub fn home(link: &str) -> &'static str {
    match link {
        _ if link.starts_with("https://calendar.google.com/") => agenda::Event::GOOGLE,
        _ if link.starts_with("https://outlook.live.com/") => agenda::Event::OUTLOOK_HOME,
        _ => agenda::Event::OUTLOOK_WORK,
    }
}

/// `Err(true)` si le service refuse le lien, `Err(false)` pour une panne passagère.
fn read_calendar(link: &str) -> std::result::Result<Vec<agenda::Event>, bool> {
    let (host, _) = link.trim_start_matches("https://").split_once('/').ok_or(true)?;
    let path = &link["https://".len() + host.len()..];
    // Chez Google, l'adresse du calendrier est aussi celle de son propriétaire : elle sert à masquer les invitations refusées.
    let owner = path.strip_prefix("/calendar/ical/").and_then(|p| p.split('/').next()).unwrap_or_default().replace("%40", "@");
    let from = local_minutes().div_euclid(1440) * 1440;
    let mut parser = agenda::Parser::new(&owner, home(link), from, from + 7 * 1440, to_local);
    match http::get(host, path, |b| parser.feed(b)) {
        Ok(200) if parser.valid => Ok(parser.finish()),
        // 200 sans agenda : une page web, donc un mauvais lien.
        Ok(200 | 400..=404 | 410) => Err(true),
        _ => Err(false),
    }
}

/// Réunit les agendas. Si l'un ne répond pas, son dernier relevé reste affiché.
fn read_agenda() -> Box<dyn FnMut(&Settings) -> Option<News>> {
    let mut known: Vec<(String, Vec<agenda::Event>)> = Vec::new();
    Box::new(move |_| {
        let links = saved_links();
        if links.is_empty() {
            return Some(News::Agenda(Agenda::Missing));
        }
        known.retain(|(link, _)| links.iter().any(|(_, l)| l == link));
        let mut refused = None;
        for (service, link) in links {
            match read_calendar(&link) {
                Err(false) => {}
                answer => {
                    known.retain(|(l, _)| *l != link);
                    match answer {
                        Ok(events) => known.push((link, events)),
                        Err(_) => refused = Some(service),
                    }
                }
            }
        }
        if known.is_empty() && refused.is_none() {
            return None;
        }
        Some(News::Agenda(Agenda::Ready(merge(known.iter().flat_map(|(_, e)| e.clone()).collect()), refused)))
    })
}

/// Trie, et n'affiche qu'une fois un rendez-vous présent dans deux agendas.
fn merge(mut events: Vec<agenda::Event>) -> Vec<agenda::Event> {
    events.sort_by(|a, b| (a.start, a.end, &a.title).cmp(&(b.start, b.end, &b.title)));
    events.dedup_by(|a, b| (a.start, a.end, &a.title, a.all_day) == (b.start, b.end, &b.title, b.all_day));
    events
}

/// Convertit une heure au mur d'un fuseau IANA vers celui du PC, avec les règles d'heure d'été de Windows.
pub fn to_local(zone: &str, wall: i64) -> i64 {
    if zone != "UTC" && !zone.contains('/') {
        return windows_zone(zone, wall).unwrap_or(wall);
    }
    let convert = || -> Result<i64> {
        let c = Calendar::new()?;
        c.ChangeCalendarSystem(h!("GregorianCalendar"))?;
        c.ChangeClock(h!("24HourClock"))?;
        let own = c.GetTimeZone()?;
        c.ChangeTimeZone(&HSTRING::from(if zone == "UTC" { "Etc/UTC" } else { zone }))?;
        let (y, m, d) = agenda::date(wall.div_euclid(1440));
        // Jour 1 d'abord : passer par « 31 février » serait refusé.
        c.SetDay(1)?;
        c.SetYear(y as i32)?;
        c.SetMonth(m as i32)?;
        c.SetDay(d as i32)?;
        c.SetHour((wall.rem_euclid(1440) / 60) as i32)?;
        c.SetMinute((wall % 60) as i32)?;
        c.ChangeTimeZone(&own)?;
        Ok(agenda::days(c.Year()?.into(), c.Month()?.into(), c.Day()?.into()) * 1440 + i64::from(c.Hour()?) * 60 + i64::from(c.Minute()?))
    };
    convert().unwrap_or(wall)
}

/// Même conversion pour les fuseaux nommés à la façon de Windows (« Romance Standard Time »), qu'emploie Outlook.
fn windows_zone(name: &str, wall: i64) -> Option<i64> {
    thread_local!(static LAST: RefCell<Option<DYNAMIC_TIME_ZONE_INFORMATION>> = const { RefCell::new(None) });
    let named = |z: &DYNAMIC_TIME_ZONE_INFORMATION| z.TimeZoneKeyName.iter().copied().take_while(|c| *c != 0).eq(name.encode_utf16());
    let zone = LAST.with_borrow(|z| z.filter(named)).or_else(|| {
        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        let mut index = 0;
        while unsafe { EnumDynamicTimeZoneInformation(index, &mut zone) } == 0 {
            if named(&zone) {
                return Some(zone);
            }
            index += 1;
        }
        None
    })?;
    LAST.set(Some(zone));
    let (y, m, d) = agenda::date(wall.div_euclid(1440));
    let there = SYSTEMTIME { wYear: y as u16, wMonth: m as u16, wDay: d as u16, wHour: (wall.rem_euclid(1440) / 60) as u16, wMinute: (wall.rem_euclid(60)) as u16, ..Default::default() };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        TzSpecificLocalTimeToSystemTimeEx(Some(&zone), &there, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTimeEx(None, &utc, &mut here).ok()?;
    }
    Some(agenda::days(here.wYear.into(), here.wMonth.into(), here.wDay.into()) * 1440 + i64::from(here.wHour) * 60 + i64::from(here.wMinute))
}

/// Journal de la base des notifications de Windows : il bouge à chaque arrivée ou départ.
pub fn journal() -> PathBuf {
    data_dir().with_file_name("Microsoft").join("Windows\\Notifications\\wpndatabase.db-wal")
}

fn read_notifications(listener: &UserNotificationListener, names: &mut Names) -> Result<Vec<Group>> {
    let list = listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()?;
    let mut items: Vec<(i64, UserNotification)> = list.into_iter().map(|n| (n.CreationTime().map_or(0, |t| t.universal_time), n)).collect();
    items.sort_by_key(|(at, _)| -at);
    let store = OnceCell::new(); // ouverte seulement s'il y a une application inconnue
    let mut groups: Vec<Group> = Vec::new();
    for (_, item) in items {
        let Ok(mut new) = describe(&item, &store, names) else { continue };
        if new.name == "Luciole" {
            continue; // l'annonce de sa propre mise à jour
        }
        new.ids.push(item.Id()?);
        match groups.iter_mut().find(|g| g.name == new.name) {
            Some(g) => g.ids.append(&mut new.ids),
            None => groups.push(new),
        }
    }
    Ok(groups)
}

/// Nom, logo, aperçu et cible du clic. Les sites ouverts dans un navigateur sont présentés sous leur propre nom.
fn describe(item: &UserNotification, store: &OnceCell<Option<Store>>, names: &mut Names) -> Result<Group> {
    let app = item.AppInfo()?;
    let id = app.AppUserModelId()?.to_string_lossy();
    let listed = names.get(&id);
    let unlisted = listed.is_none();
    let (name, logo) = match listed {
        Some(found) => found,
        None => {
            let name = app.DisplayInfo()?.DisplayName()?.to_string_lossy();
            (name.clone(), Logo::of(&name))
        }
    };
    let site = match logo {
        Logo::Known(_) => None,
        _ => store.get_or_init(|| Store::open(&journal().with_extension("db"))).as_ref().and_then(|s| s.site(item.Id().ok()?)),
    };
    let (name, logo, open, from) = match site {
        Some(site) if site.ends_with("slack.com") => ("Slack".into(), Logo::Known(1), "https://app.slack.com/client".into(), Some(name)),
        Some(site) if site.starts_with("teams.") => ("Teams".into(), Logo::Known(2), format!("https://{site}/"), Some(name)),
        Some(site) => (site.trim_start_matches("www.").into(), Logo::of(&site), format!("https://{site}/"), Some(name)),
        None => (name, logo, format!("shell:AppsFolder\\{id}"), None),
    };
    if (unlisted || from.is_some()) && name != "Luciole" {
        apps::remember(&name);
    }
    let binding = item.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
    let texts = binding.GetTextElements()?.into_iter().filter_map(|t| t.Text().ok()).map(|t| t.to_string_lossy().split_whitespace().collect::<Vec<_>>().join(" ")).filter(|t| !t.is_empty());
    Ok(Group { name, logo, from, text: texts.take(2).collect::<Vec<_>>().join(" : "), ids: Vec::new(), open })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prochaine_pluie() {
        assert_eq!(outlook(3, &[3, 3, 61, 61], 16), "pluie à 18 h");
        assert_eq!(outlook(3, &[3, 71], 23), "neige à 0 h");
        assert_eq!(outlook(61, &[61, 61, 3], 13), "sec dès 15 h");
        assert_eq!(outlook(61, &[61, 61], 13), "jusqu’à demain");
        assert_eq!(outlook(2, &[2, 3], 13), "pas de pluie prévue");
    }

    /// Relevés réels, hors des tests courants : `cargo test -- --ignored --nocapture reseau`.
    #[test]
    #[ignore]
    fn reseau() {
        let mut size = 0;
        println!("{:?}", http::get("api.open-meteo.com", "/v1/forecast?latitude=48.85&longitude=2.35&current=temperature_2m", |b| size += b.len()));
        println!("{size} octets");
        let Some(News::Weather(w)) = read_weather(&Settings { city: Some(City { name: "Paris".into(), region: String::new(), latitude: 48.85, longitude: 2.35 }), ..Default::default() }) else { panic!("pas de météo") };
        println!("{}° {} / {} / dès {} h : {:?}", w.degrees, w.label, w.next, w.from, w.hours);
        // Calendrier public des jours fériés français, au même format que le lien secret.
        let from = agenda::days(2026, 12, 20) * 1440;
        let mut parser = agenda::Parser::new("", agenda::Event::GOOGLE, from, from + 14 * 1440, to_local);
        let mut size = 0;
        let status = http::get("calendar.google.com", "/calendar/ical/fr.french%23holiday%40group.v.calendar.google.com/public/basic.ics", |b| {
            size += b.len();
            parser.feed(b);
        });
        let valid = parser.valid;
        println!("{status:?} {size} octets, agenda {valid} {:?}", parser.finish().iter().map(|e| (agenda::date(e.start / 1440), e.title.clone())).collect::<Vec<_>>());
    }

    /// La réponse arrive avant la fin du programme, qui s'arrête ensuite tout seul.
    #[test]
    fn conversation() {
        let mut shell = Command::new("cmd");
        shell.arg("/q");
        let start = Instant::now();
        assert_eq!(talk(shell, "echo un\r\necho deux\r\n", |line| line.ends_with("deux")).map(|l| l.ends_with("deux")), Some(true));
        assert!(start.elapsed().as_secs() < 3);
        let mut mute = Command::new("cmd");
        mute.args(["/c", "exit"]);
        assert_eq!(talk(mute, "", |_| true), None);
    }

    #[test]
    #[ignore]
    fn programme_externe() {
        let start = Instant::now();
        let mut slow = Command::new("ping");
        slow.args(["-n", "45", "127.0.0.1"]);
        assert!(output(slow).is_none() && start.elapsed().as_secs() == 30);
    }

    /// Chaîne complète de l'agenda, du fichier `agenda.txt` à la carte. À lancer avec LOCALAPPDATA vers un dossier d'essai.
    #[test]
    #[ignore]
    fn lien() {
        assert!(data_dir().to_string_lossy().contains("essai"), "ce test écrase agenda.txt");
        let state = |links: &str| {
            std::fs::create_dir_all(data_dir()).unwrap();
            std::fs::write(data_dir().join("agenda.txt"), links).unwrap();
            read_agenda()(&Settings::default())
        };
        let good = "https://calendar.google.com/calendar/ical/fr.french%23holiday%40group.v.calendar.google.com/public/basic.ics\n";
        let bad = "https://outlook.office365.com/owa/calendar/0@exemple.fr/0/calendar.html\n";
        let Some(News::Agenda(Agenda::Ready(events, None))) = state(good) else { panic!("lecture") };
        println!("{:?}", events.iter().map(|e| (agenda::date(e.start / 1440), &e.title)).collect::<Vec<_>>());
        println!("refus Outlook : {:?}", http::get("outlook.office365.com", "/owa/calendar/0@exemple.fr/0/calendar.ics", |_| ()));
        let Some(News::Agenda(Agenda::Ready(both, Some("Outlook")))) = state(&format!("{good}{bad}")) else { panic!("un refus ne doit pas cacher l'autre agenda") };
        assert_eq!(both, events);
        for link in ["https://outlook.office365.com/owa/calendar/a@b.fr/2/calendar.html", "https://calendar.google.com/calendar/ical/c/private-3/basic.ics"] {
            save_link(calendar_link(link).unwrap()).unwrap();
        }
        assert_eq!(saved_links().iter().map(|(s, l)| (*s, l.rsplit('/').nth(1).unwrap())).collect::<Vec<_>>(), [("Outlook", "2"), ("Google", "private-3")]);
        assert!(matches!(state("https://calendar.google.com/calendar/ical/personne%40exemple.fr/private-0/basic.ics"), Some(News::Agenda(Agenda::Ready(none, Some("Google")))) if none.is_empty()));
    }

    /// Lit les vrais agendas enregistrés, sans rien montrer de leur contenu.
    #[test]
    #[ignore]
    fn compte() {
        let services: Vec<_> = saved_links().into_iter().map(|l| l.0).collect();
        for (service, link) in saved_links() {
            let Ok(events) = read_calendar(&link) else { println!("{service} : pas de réponse"); continue };
            let timed: Vec<_> = events.iter().filter(|e| !e.all_day).collect();
            let odd = timed.iter().filter(|e| !(7 * 60..20 * 60).contains(&e.start.rem_euclid(1440))).count();
            let generic = events.iter().filter(|e| ["", "Occupé", "Occupé(e)", "Busy", "Provisoire", "Tentative", "Absent", "Absent(e)", "Away", "Libre", "Free"].contains(&e.title.trim())).count();
            // Une somme des horaires, à comparer à une autre lecture du même agenda sans rien montrer.
            let sum: i64 = timed.iter().map(|e| e.start + e.end).sum();
            println!("{service} : {} événements dont {} à heure fixe, {odd} hors 7 h-20 h, {generic} sans vrai titre, somme {sum}", events.len(), timed.len());
        }
        match read_agenda()(&Settings::default()) {
            Some(News::Agenda(Agenda::Ready(events, refused))) => println!("{services:?} : {} événements sur 7 jours, refus {refused:?}", events.len()),
            _ => println!("{services:?} : rien à lire"),
        }
    }

    /// Demande des notifications d'essai envoyées par `outils/toast.ps1` ; seules celles-là sont retirées.
    #[test]
    #[ignore]
    fn retrait() {
        let listener = UserNotificationListener::Current().unwrap();
        let mine = || read_notifications(&listener, &mut Names::default()).unwrap().into_iter().filter(|g| g.text.starts_with("Essai widgets")).collect::<Vec<_>>();
        let before = mine();
        before.iter().for_each(|g| println!("{} {:?} {} | {} | {}", g.name, g.logo, g.ids.len(), g.text, g.open));
        before.iter().flat_map(|g| &g.ids).for_each(|id| listener.RemoveNotification(*id).unwrap());
        assert!(!before.is_empty() && mine().is_empty());
    }

    #[test]
    #[ignore]
    fn ouverture() {
        let dir = std::env::temp_dir();
        let (script, proof) = (dir.join("luciole-essai.vbs"), dir.join("luciole-essai.txt"));
        std::fs::write(&script, format!("CreateObject(\"Scripting.FileSystemObject\").CreateTextFile \"{}\"", proof.display())).unwrap();
        crate::open(script.to_str().unwrap());
        std::thread::sleep(Duration::from_secs(3));
        let done = proof.exists();
        _ = (std::fs::remove_file(script), std::fs::remove_file(proof));
        assert!(done);
    }

    #[test]
    fn liens() {
        for (text, wrong) in [("https://calendar.google.com/calendar/embed?src=x", true), ("<iframe src=\"https://calendar.google.com/calendar/embed\">", true), ("https://calendar.google.com/calendar/ical/x/private-1/basic.ics", false), ("https://outlook.office365.com/owa/calendar/x/calendar.html", false), ("https://exemple.fr/", false), ("bonjour", false)] {
            assert_eq!(wrong_link(text), wrong, "{text}");
        }
        let of = |s: &str| calendar_link(s).map(|(service, link)| (service, link.rsplit('/').next().unwrap().to_owned()));
        assert_eq!(of(" https://calendar.google.com/calendar/ical/a%40b.fr/private-1/basic.ics\r\n"), Some(("Google", "basic.ics".into())));
        assert_eq!(of("https://outlook.office365.com/owa/calendar/x@y.fr/1/calendar.html"), Some(("Outlook", "calendar.ics".into())));
        assert_eq!(of("https://outlook.live.com/owa/calendar/1/2/cid-3/calendar.ics"), Some(("Outlook", "calendar.ics".into())));
        assert_eq!(of("https://calendar.google.com/calendar/embed?src=a"), None);
        assert_eq!(of("https://exemple.fr/calendar/basic.ics"), None);
        assert_eq!(of("bonjour"), None);
    }

    #[test]
    fn doublons() {
        let e = |start, title: &str| agenda::Event { start, end: start + 30, title: title.into(), all_day: false, home: agenda::Event::GOOGLE };
        assert_eq!(merge(vec![e(60, "B"), e(0, "A"), e(60, "B"), e(60, "C")]), [e(0, "A"), e(60, "B"), e(60, "C")]);
    }

    #[test]
    fn fuseaux() {
        // Le PC est à l'heure de Paris : hiver UTC+1, été UTC+2, et New York 6 h derrière.
        let t = |m, d, h: i64| agenda::days(2026, m, d) * 1440 + h * 60;
        assert_eq!(to_local("UTC", t(12, 23, 15)), t(12, 23, 16));
        assert_eq!(to_local("UTC", t(7, 1, 15)), t(7, 1, 17));
        assert_eq!(to_local("America/New_York", t(12, 31, 20)), t(1, 1, 2) + 365 * 1440);
        assert_eq!(to_local("Europe/Paris", t(3, 31, 9)), t(3, 31, 9));
        // Mêmes fuseaux, nommés par Outlook.
        assert_eq!(to_local("Romance Standard Time", t(12, 23, 15)), t(12, 23, 15));
        assert_eq!(to_local("Eastern Standard Time", t(12, 23, 9)), t(12, 23, 15));
        assert_eq!(to_local("GMT Standard Time", t(7, 1, 9)), t(7, 1, 10));
        assert_eq!(to_local("UTC", t(7, 1, 9)), t(7, 1, 11));
        assert_eq!(to_local("Fuseau inconnu", t(7, 1, 9)), t(7, 1, 9));
    }
}
