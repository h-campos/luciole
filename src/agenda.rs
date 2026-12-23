//! Lecture d'un agenda iCal ligne par ligne, sans jamais garder le fichier entier en mémoire.
//! Les instants sont des minutes « au mur » depuis le 1er janvier 1970, dans le fuseau du PC une fois convertis.

const DAY: i64 = 1440;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub start: i64,
    pub end: i64,
    pub title: String,
    pub all_day: bool,
    /// Page web de l'agenda d'où il vient.
    pub home: &'static str,
}

impl Event {
    pub const GOOGLE: &str = "https://calendar.google.com/calendar/r";
    pub const OUTLOOK_WORK: &str = "https://outlook.office.com/calendar/";
    pub const OUTLOOK_HOME: &str = "https://outlook.live.com/calendar/";
}

/// Jours depuis 1970 pour une date du calendrier grégorien.
pub fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Inverse de `days` : (année, mois, jour).
pub fn date(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}

/// Jour de la semaine, 0 = lundi.
pub fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

#[derive(Default)]
struct Raw {
    uid: String,
    title: String,
    zone: String,
    start: Option<i64>,
    end: Option<i64>,
    length: Option<i64>,
    all_day: bool,
    rule: Option<String>,
    except: Vec<i64>,
    /// Heure d'origine d'une occurrence déplacée, et son fuseau.
    replaces: Option<(i64, String)>,
    dropped: bool,
}

/// `to_local(fuseau, minutes)` convertit une heure au mur vers le fuseau du PC ("UTC" ou nom IANA).
pub struct Parser<F: Fn(&str, i64) -> i64> {
    to_local: F,
    home: &'static str,
    owner: String,
    from: i64,
    to: i64,
    bytes: Vec<u8>,
    line: String,
    event: Option<Raw>,
    /// (identifiant, occurrence déplacée ?, événement)
    found: Vec<(String, bool, Event)>,
    replaced: Vec<(String, i64)>,
    pub valid: bool,
}

impl<F: Fn(&str, i64) -> i64> Parser<F> {
    /// Garde les événements qui touchent [`from`, `to`[. `owner` : adresse dont les refus sont ignorés.
    pub fn new(owner: &str, home: &'static str, from: i64, to: i64, to_local: F) -> Self {
        Self { to_local, home, owner: owner.to_lowercase(), from, to, bytes: Vec::new(), line: String::new(), event: None, found: Vec::new(), replaced: Vec::new(), valid: false }
    }

    pub fn feed(&mut self, chunk: &[u8]) {
        for &b in chunk {
            if b != b'\n' {
                self.bytes.push(b);
                continue;
            }
            let raw = std::mem::take(&mut self.bytes);
            let text = String::from_utf8_lossy(&raw);
            let text = text.trim_end_matches('\r');
            // Une ligne qui commence par une espace prolonge la précédente.
            if let Some(rest) = text.strip_prefix([' ', '\t']) {
                self.line.push_str(rest);
            } else {
                let full = std::mem::replace(&mut self.line, text.to_owned());
                self.handle(&full);
            }
        }
    }

    pub fn finish(mut self) -> Vec<Event> {
        self.feed(b"\n\n");
        let replaced = self.replaced;
        let mut events: Vec<Event> = self.found.into_iter().filter(|(uid, moved, e)| *moved || !replaced.iter().any(|(u, start)| u == uid && *start == e.start)).map(|(_, _, e)| e).collect();
        events.sort_by(|a, b| (a.start, a.end, &a.title).cmp(&(b.start, b.end, &b.title)));
        events
    }

    fn handle(&mut self, line: &str) {
        let Some((head, value)) = split(line) else { return };
        let mut parts = head.split(';');
        let name = parts.next().unwrap_or_default().to_ascii_uppercase();
        match (name.as_str(), value) {
            ("BEGIN", "VCALENDAR") => self.valid = true,
            ("BEGIN", "VEVENT") => self.event = Some(Raw::default()),
            ("END", "VEVENT") => {
                if let Some(raw) = self.event.take() {
                    self.close(raw);
                }
            }
            _ => {}
        }
        let Some(e) = &mut self.event else { return };
        let zone = || if value.ends_with('Z') { "UTC".to_owned() } else { parts.clone().find_map(|p| p.strip_prefix("TZID=")).unwrap_or("").trim_matches('"').to_owned() };
        match name.as_str() {
            "UID" => e.uid = value.to_owned(),
            "SUMMARY" => e.title = value.replace("\\n", " ").replace("\\,", ",").replace("\\;", ";").replace("\\\\", "\\"),
            "DTSTART" => {
                e.start = wall(value);
                e.all_day = !value.contains('T');
                e.zone = zone();
            }
            "DTEND" => e.end = wall(value),
            "DURATION" => e.length = duration(value),
            "RRULE" => e.rule = Some(value.to_owned()),
            "EXDATE" => e.except.extend(value.split(',').filter_map(wall)),
            "RECURRENCE-ID" => e.replaces = wall(value).map(|t| (t, zone())),
            "STATUS" => e.dropped |= value == "CANCELLED",
            "ATTENDEE" => e.dropped |= head.contains("PARTSTAT=DECLINED") && !self.owner.is_empty() && value.to_lowercase().ends_with(&self.owner),
            _ => {}
        }
    }

    fn close(&mut self, e: Raw) {
        let Some(start) = e.start else { return };
        let length = e.end.map(|end| end - start).or(e.length).unwrap_or(if e.all_day { DAY } else { 0 }).max(0);
        // Marge d'un jour : le décalage horaire peut faire changer de date.
        let near = |t: i64| t < self.to + DAY && t + length > self.from - DAY;
        let local = |zone: &str, t: i64| if e.all_day || zone.is_empty() { t } else { (self.to_local)(zone, t) };
        if let Some((original, zone)) = &e.replaces
            && *original > self.from - 2 * DAY
            && *original < self.to + 2 * DAY
        {
            self.replaced.push((e.uid.clone(), local(zone, *original)));
        }
        if e.dropped {
            return;
        }
        let mut starts = Vec::new();
        match &e.rule {
            None if near(start) => starts.push(start),
            None => {}
            Some(rule) => {
                let rule = Rule::parse(rule, start, |utc| (self.to_local)("UTC", utc));
                let first = (self.from - DAY - length).div_euclid(DAY).max(start.div_euclid(DAY));
                for day in first..=(self.to + DAY).div_euclid(DAY) {
                    let at = day * DAY + start.rem_euclid(DAY);
                    if rule.hits(day) && at <= rule.until && !e.except.contains(&at) && rule.within_count(day) {
                        starts.push(at);
                    }
                }
            }
        }
        for at in starts {
            let event = Event { start: local(&e.zone, at), end: local(&e.zone, at + length), title: if e.title.is_empty() { "Sans titre".into() } else { e.title.clone() }, all_day: e.all_day, home: self.home };
            if event.start < self.to && (event.end > self.from || event.start >= self.from) {
                self.found.push((e.uid.clone(), e.replaces.is_some(), event));
            }
        }
    }
}

/// Sépare « NOM;PARAM="a:b" » de la valeur, au premier deux-points hors guillemets.
fn split(line: &str) -> Option<(&str, &str)> {
    let mut quoted = false;
    let at = line.find(|c| {
        quoted ^= c == '"';
        c == ':' && !quoted
    })?;
    Some((&line[..at], &line[at + 1..]))
}

/// « 20261222T150000 » ou « 20261222 » vers des minutes.
fn wall(s: &str) -> Option<i64> {
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let day = days(n(0..4)?, n(4..6)?, n(6..8)?) * DAY;
    if s.as_bytes().get(8) == Some(&b'T') { Some(day + n(9..11)? * 60 + n(11..13)?) } else { Some(day) }
}

/// « 2026-12-22T15:00:00Z », « 2026-12-22T15:00:00+01:00 » ou « 2026-12-22 » vers des minutes, en temps universel s'il y a un décalage.
pub fn iso(s: &str) -> Option<i64> {
    let (head, tail) = s.split_at_checked(19).unwrap_or((s, ""));
    let shift = tail.rfind(['+', '-']).and_then(|i| {
        let (h, m) = tail[i + 1..].split_once(':')?;
        Some((h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?) * if tail[i..].starts_with('-') { -1 } else { 1 })
    });
    Some(wall(&head.replace(['-', ':'], ""))? - shift.unwrap_or(0))
}

/// Durée ISO 8601 (« PT1H30M », « P1D »).
fn duration(s: &str) -> Option<i64> {
    let (mut total, mut n) = (0, 0);
    for c in s.trim_start_matches('+').chars() {
        match c {
            '0'..='9' => n = n * 10 + i64::from(c as u8 - b'0'),
            'W' => total += std::mem::take(&mut n) * 7 * DAY,
            'D' => total += std::mem::take(&mut n) * DAY,
            'H' => total += std::mem::take(&mut n) * 60,
            'M' => total += std::mem::take(&mut n),
            'S' => n = 0,
            'P' | 'T' => {}
            _ => return None,
        }
    }
    Some(total)
}

struct Rule {
    freq: String,
    interval: i64,
    until: i64,
    count: Option<i64>,
    /// (rang dans le mois ou 0, jour de semaine)
    by_day: Vec<(i64, i64)>,
    by_month_day: Vec<i64>,
    by_month: Vec<i64>,
    start: i64,
}

impl Rule {
    fn parse(s: &str, start: i64, from_utc: impl Fn(i64) -> i64) -> Self {
        let mut r = Rule { freq: String::new(), interval: 1, until: i64::MAX, count: None, by_day: vec![], by_month_day: vec![], by_month: vec![], start: start.div_euclid(DAY) };
        for (key, value) in s.split(';').filter_map(|p| p.split_once('=')) {
            let numbers = || value.split(',').filter_map(|v| v.parse().ok()).collect();
            match key {
                "FREQ" => r.freq = value.to_owned(),
                "INTERVAL" => r.interval = value.parse().unwrap_or(1).max(1),
                "COUNT" => r.count = value.parse().ok(),
                "UNTIL" => {
                    r.until = wall(value).map_or(i64::MAX, |t| match () {
                        _ if value.ends_with('Z') => from_utc(t),
                        _ if value.contains('T') => t,
                        _ => t + DAY - 1,
                    });
                }
                "BYDAY" => {
                    r.by_day = value
                        .split(',')
                        .filter_map(|v| {
                            let at = v.len().checked_sub(2)?;
                            let day = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|d| *d == &v[at..])?;
                            Some((v[..at].parse().unwrap_or(0), day as i64))
                        })
                        .collect();
                }
                "BYMONTHDAY" => r.by_month_day = numbers(),
                "BYMONTH" => r.by_month = numbers(),
                _ => {}
            }
        }
        r
    }

    fn hits(&self, day: i64) -> bool {
        if day < self.start {
            return false;
        }
        let ((y, m, d), (sy, sm, sd)) = (date(day), date(self.start));
        let on = |default: bool| if self.by_day.is_empty() { default } else { self.by_day.iter().any(|(_, w)| *w == weekday(day)) };
        let in_month = || {
            let last = days(if m == 12 { y + 1 } else { y }, m % 12 + 1, 1) - days(y, m, 1);
            if !self.by_month_day.is_empty() {
                return self.by_month_day.iter().any(|n| if *n > 0 { *n == d } else { last + n + 1 == d });
            }
            if self.by_day.is_empty() {
                return d == sd;
            }
            self.by_day.iter().any(|(n, w)| *w == weekday(day) && (*n == 0 || *n == (d - 1) / 7 + 1 || *n == -((last - d) / 7 + 1)))
        };
        let month_ok = self.by_month.is_empty() || self.by_month.contains(&m);
        month_ok
            && match self.freq.as_str() {
                "DAILY" => (day - self.start) % self.interval == 0 && on(true),
                "WEEKLY" => {
                    let monday = |x: i64| x - weekday(x);
                    (monday(day) - monday(self.start)) / 7 % self.interval == 0 && on(weekday(day) == weekday(self.start))
                }
                "MONTHLY" => ((y - sy) * 12 + m - sm) % self.interval == 0 && in_month(),
                "YEARLY" => (y - sy) % self.interval == 0 && (m == sm || !self.by_month.is_empty()) && in_month(),
                _ => false,
            }
    }

    fn within_count(&self, day: i64) -> bool {
        self.count.is_none_or(|max| (self.start..=day).filter(|d| self.hits(*d)).count() as i64 <= max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &str, from: i64, to: i64) -> Vec<(i64, i64, String)> {
        // Paris en hiver, pour les tests : UTC+1, et New York à UTC-5.
        let mut p = Parser::new("moi@exemple.fr", Event::GOOGLE, from, to, |z, t| match z {
            "UTC" => t + 60,
            "America/New_York" => t + 360,
            _ => t,
        });
        let text = format!("BEGIN:VCALENDAR\r\n{}\r\nEND:VCALENDAR\r\n", body.trim().replace('\n', "\r\n"));
        // Découpage volontairement étroit : les blocs réseau coupent n'importe où.
        text.as_bytes().chunks(7).for_each(|c| p.feed(c));
        assert!(p.valid);
        p.finish().into_iter().map(|e| ((e.start - from) / DAY, e.start.rem_euclid(DAY), e.title)).collect()
    }

    fn on(y: i64, m: i64, d: i64) -> i64 {
        days(y, m, d) * DAY
    }

    #[test]
    fn calendrier() {
        assert_eq!(days(1970, 1, 1), 0);
        assert_eq!(date(days(2028, 2, 29)), (2028, 2, 29));
        assert_eq!(weekday(days(2026, 12, 23)), 2); // mercredi
        assert_eq!(duration("PT1H30M"), Some(90));
    }

    #[test]
    fn simples_fuseaux_et_lignes_pliees() {
        let got = read(
            "BEGIN:VEVENT\nUID:a\nDTSTART;TZID=Europe/Paris:20261223T150000\nDTEND;TZID=Europe/Paris:20261223T154500\nSUMMARY:Point produ\n it\\, équipe\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:b\nDTSTART:20261223T160000Z\nDTEND:20261223T163000Z\nSUMMARY:UTC\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:c\nDTSTART;TZID=America/New_York:20261223T200000\nDURATION:PT1H\nSUMMARY:NY\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:d\nDTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:20261225\nSUMMARY:Réveillon\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:e\nDTSTART:20251223T160000Z\nSUMMARY:Vieux\nEND:VEVENT",
            on(2026, 12, 23),
            on(2026, 12, 30),
        );
        assert_eq!(got, [(0, 900, "Point produit, équipe".into()), (0, 1020, "UTC".into()), (1, 0, "Réveillon".into()), (1, 120, "NY".into())]);
    }

    #[test]
    fn repetitions() {
        let week = |rule: &str, extra: &str| read(&format!("BEGIN:VEVENT\nUID:r\nDTSTART;TZID=Europe/Paris:20261102T093000\nDTEND;TZID=Europe/Paris:20261102T100000\nRRULE:{rule}\n{extra}SUMMARY:R\nEND:VEVENT"), on(2026, 12, 21), on(2026, 12, 28)).iter().map(|e| e.0).collect::<Vec<_>>();
        assert_eq!(week("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", ""), [0, 1, 2, 3, 4]);
        assert_eq!(week("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", "EXDATE;TZID=Europe/Paris:20261223T093000\n"), [0, 1, 3, 4]);
        assert_eq!(week("FREQ=WEEKLY;INTERVAL=2", ""), Vec::<i64>::new()); // 2 nov. + 14 j : 14 puis 28 décembre
        assert_eq!(week("FREQ=DAILY;INTERVAL=2", ""), [1, 3, 5]);
        assert_eq!(week("FREQ=DAILY;COUNT=51", ""), [0, 1]); // le 51e jour est le 22 décembre
        assert_eq!(week("FREQ=DAILY;UNTIL=20261222T083000Z", ""), [0, 1]);
        assert_eq!(week("FREQ=DAILY;UNTIL=20261222T225959Z", ""), [0, 1]); // fin du 22 à Paris, pas le 23
        assert_eq!(week("FREQ=DAILY;UNTIL=20261222", ""), [0, 1]);
        assert_eq!(week("FREQ=MONTHLY;BYDAY=4TU", ""), [1]);
        assert_eq!(week("FREQ=MONTHLY;BYDAY=-1FR", ""), [4]);
        assert_eq!(week("FREQ=MONTHLY;BYMONTHDAY=24", ""), [3]);
        assert_eq!(week("FREQ=YEARLY", ""), Vec::<i64>::new());
    }

    /// Forme des agendas publiés par Outlook : fuseaux aux noms de Windows, règle avant le début, référence en UTC.
    #[test]
    fn outlook() {
        let got = read(
            "BEGIN:VTIMEZONE\nTZID:Romance Standard Time\nBEGIN:STANDARD\nDTSTART:16010101T030000\nRRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=10\nEND:STANDARD\nEND:VTIMEZONE\n\
             BEGIN:VEVENT\nRRULE:FREQ=WEEKLY;UNTIL=20270630T080000Z;INTERVAL=1;BYDAY=MO,WE;WKST=MO\nEXDATE;TZID=Romance Standard Time:20261228T100000\nUID:040000008200E00074C5B7101A82E008\nSUMMARY:Point équipe\nDTSTART;TZID=Romance Standard Time:20261102T100000\nDTEND;TZID=Romance Standard Time:20261102T103000\nSTATUS:CONFIRMED\nX-MICROSOFT-CDO-BUSYSTATUS:BUSY\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:040000008200E00074C5B7101A82E008\nRECURRENCE-ID:20261223T090000Z\nSUMMARY:Point équipe\nDTSTART;TZID=Romance Standard Time:20261223T140000\nDTEND;TZID=Romance Standard Time:20261223T143000\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:c\nSUMMARY:Congés\nDTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:20261226\nEND:VEVENT",
            on(2026, 12, 21),
            on(2026, 12, 30),
        );
        assert_eq!(got, [(0, 600, "Point équipe".into()), (2, 840, "Point équipe".into()), (3, 0, "Congés".into())]);
    }

    #[test]
    fn deplacements_annulations_refus() {
        let got = read(
            "BEGIN:VEVENT\nUID:r\nRECURRENCE-ID;TZID=Europe/Paris:20261222T093000\nDTSTART;TZID=Europe/Paris:20261222T113000\nDTEND;TZID=Europe/Paris:20261222T120000\nSUMMARY:Déplacé\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:r\nDTSTART;TZID=Europe/Paris:20261221T093000\nDTEND;TZID=Europe/Paris:20261221T100000\nRRULE:FREQ=DAILY;COUNT=4\nSUMMARY:Daily\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:r\nRECURRENCE-ID;TZID=Europe/Paris:20261223T093000\nDTSTART;TZID=Europe/Paris:20261223T093000\nSTATUS:CANCELLED\nSUMMARY:Daily\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:x\nDTSTART:20261221T100000Z\nATTENDEE;PARTSTAT=DECLINED;CN=Moi:mailto:Moi@exemple.fr\nSUMMARY:Refusé\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:y\nDTSTART:20261221T110000Z\nATTENDEE;PARTSTAT=DECLINED;CN=\"X:Y\":mailto:autre@exemple.fr\nSUMMARY:Gardé\nEND:VEVENT",
            on(2026, 12, 21),
            on(2026, 12, 28),
        );
        assert_eq!(got, [(0, 570, "Daily".into()), (0, 720, "Gardé".into()), (1, 690, "Déplacé".into()), (3, 570, "Daily".into())]);
    }
}
