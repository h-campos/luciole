//! Contenu de chaque carte, en une ou deux colonnes (`wide`). Aucune dépendance à Windows : ces fonctions se testent hors écran.

use crate::agenda::{self, Event};
use crate::draw::{Canvas, DIM, HOT, INNER, Logo, OFF, ON, Weight::*, measure, wrap};
use crate::lang::{Both, english, say, t, tf};
use crate::usage::{Asleep, Failure, Money, SOURCES, Span, State, States, Usage, Window, shown};
use crate::{AGENDA, AI, BATTERIES, CLOCK, GITHUB, MUSIC, NOTIFICATIONS, PC, POMODORO, TODO, WEATHER, machine, pomodoro, tasks, year};

pub const COVER_CELLS: usize = 41 * 41;

/// Une carte vide, d'une ou deux colonnes.
pub fn card(wide: bool) -> Canvas {
    Canvas::card(if wide { 310 } else { 148 }, 148)
}

#[derive(Clone, Default)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub cover: Option<Vec<u32>>,
    pub playing: bool,
    /// Position connue (ms) et l'instant système (ms) où elle était exacte.
    pub position: i64,
    pub at: i64,
    /// Horodatage du dernier relevé envoyé par le lecteur.
    pub stamp: i64,
    pub duration: i64,
    pub volume: Option<f32>,
}

impl Track {
    pub fn position_at(&self, now: i64) -> i64 {
        let moved = if self.playing && self.at > 0 { (now - self.at).max(0) } else { 0 };
        (self.position + moved).clamp(0, self.duration.max(0))
    }

    /// Applique un relevé. Si le lecteur change d'état sans renvoyer sa position, on part de celle qu'on affichait.
    pub fn update(&mut self, playing: bool, position: i64, duration: i64, stamp: i64, now: i64) {
        if stamp != self.stamp || duration != self.duration {
            (self.position, self.at) = (position, stamp);
        } else if playing != self.playing {
            (self.position, self.at) = (self.position_at(now), now);
        }
        (self.playing, self.duration, self.stamp) = (playing, duration, stamp);
    }
}

pub struct Moment {
    pub year: u16,
    pub hour: u16,
    pub minute: u16,
    pub weekday: u16,
    pub day: u16,
    pub month: u16,
}

/// Numéro de semaine : celle du 1er janvier qui contient son jeudi porte le numéro 1.
fn week_number(day: i64, year: i64) -> i64 {
    let thursday = day - agenda::weekday(day) + 3;
    let first = [year + 1, year, year - 1].map(|y| agenda::days(y, 1, 1)).into_iter().find(|d| *d <= thursday).unwrap_or(thursday);
    (thursday - first) / 7 + 1
}

/// Mois, de 1 à 12.
pub fn month_name(month: i64) -> &'static str {
    const MONTHS: [Both; 12] = [("janvier", "January"), ("février", "February"), ("mars", "March"), ("avril", "April"), ("mai", "May"), ("juin", "June"), ("juillet", "July"), ("août", "August"), ("septembre", "September"), ("octobre", "October"), ("novembre", "November"), ("décembre", "December")];
    say(MONTHS[month as usize - 1])
}

/// Jour de la semaine, 0 pour lundi.
pub fn day_name(day: i64) -> &'static str {
    const DAYS: [Both; 7] = [("Lundi", "Monday"), ("Mardi", "Tuesday"), ("Mercredi", "Wednesday"), ("Jeudi", "Thursday"), ("Vendredi", "Friday"), ("Samedi", "Saturday"), ("Dimanche", "Sunday")];
    say(DAYS[day.rem_euclid(7) as usize])
}

/// En large : le jour en toutes lettres et le mois en points, un par jour.
fn month(c: &mut Canvas, m: &Moment) {
    let (year, month, day) = (i64::from(m.year), i64::from(m.month.clamp(1, 12)), i64::from(m.day));
    let first = agenda::days(year, month, 1);
    let next = if month == 12 { agenda::days(year + 1, 1, 1) } else { agenda::days(year, month + 1, 1) };
    c.text(day_name(i64::from(m.weekday) + 6), 164.0, 29.0, 15.0, Semibold, ON, 0.0, 130.0);
    c.text(&format!("{day} {}", month_name(month)), 164.0, 46.0, 12.0, Regular, DIM, 0.0, 130.0);
    for i in 0..next - first {
        let cell = agenda::weekday(first) + i;
        let (r, color) = match (i + 1).cmp(&day) {
            std::cmp::Ordering::Equal => (4.2, HOT),
            std::cmp::Ordering::Less => (3.0, ON),
            std::cmp::Ordering::Greater => (3.0, 0x4a4a51),
        };
        c.disc(168.0 + (cell % 7) as f32 * 12.0, 66.0 + (cell / 7) as f32 * 13.0, if cell % 7 > 4 && i + 1 != day { 1.8 } else { r }, color);
    }
    c.text(t("sem.", "week"), 294.0, 119.0, 11.0, Regular, DIM, 1.0, 40.0);
    c.text(&week_number(first + day - 1, year).to_string(), 294.0, 134.0, 13.0, Semibold, ON, 1.0, 40.0);
}

pub fn clock(m: &Moment, wide: bool) -> Canvas {
    const DAYS: [Both; 7] = [("dim.", "Sun"), ("lun.", "Mon"), ("mar.", "Tue"), ("mer.", "Wed"), ("jeu.", "Thu"), ("ven.", "Fri"), ("sam.", "Sat")];
    const MONTHS: [Both; 12] = [("janv.", "Jan"), ("févr.", "Feb"), ("mars", "Mar"), ("avr.", "Apr"), ("mai", "May"), ("juin", "Jun"), ("juil.", "Jul"), ("août", "Aug"), ("sept.", "Sep"), ("oct.", "Oct"), ("nov.", "Nov"), ("déc.", "Dec")];
    let mut c = card(wide);
    if wide {
        month(&mut c, m);
    }
    for i in 0..60u16 {
        let a = i as f32 / 60.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let color = if i == m.minute { HOT } else if i < m.minute { ON } else { OFF };
        c.disc(74.0 + 61.0 * a.cos(), 74.0 + 61.0 * a.sin(), if i % 5 == 0 { 2.3 } else { 1.6 }, color);
    }
    // En large, la date est déjà à côté.
    c.digits(&format!("{:02}:{:02}", m.hour, m.minute), 24, if wide { 61 } else { 56 }, 4, 3, ON);
    if wide {
        return c;
    }
    let date = format!("{} {} {}", say(DAYS[m.weekday as usize % 7]), m.day, say(MONTHS[(m.month as usize).clamp(1, 12) - 1]));
    c.text(&date, 74.0, 108.0, 11.0, Regular, DIM, 0.5, 100.0);
    c
}

/// Zones cliquables de la carte musique, en px.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Previous,
    Toggle,
    Next,
    Volume(f32),
}

pub fn music_hit(x: i32, y: i32, wide: bool) -> Option<Hit> {
    match (x, y) {
        (60..=86, 18..=52) if !wide => Some(Hit::Previous),
        (87..=113, 18..=52) if !wide => Some(Hit::Toggle),
        (114..=140, 18..=52) if !wide => Some(Hit::Next),
        _ if !wide => None,
        (272..=300, 10..=138) => Some(Hit::Volume(((135 - y) as f32 / 122.0).clamp(0.0, 1.0))),
        (150..=178, 103..=135) => Some(Hit::Previous),
        (189..=221, 103..=135) => Some(Hit::Toggle),
        (232..=260, 103..=135) => Some(Hit::Next),
        _ => None,
    }
}

/// Tout ce qui ne bouge qu'au changement de morceau ou d'état ; la progression est ajoutée par-dessus.
pub fn music_base(track: &Track, wide: bool) -> Canvas {
    let mut c = card(wide);
    if !wide {
        c.cover(13, 13, 15, track.cover.as_deref());
        controls(&mut c, 99.5, 35.0, 13.0, 26.0, track.playing);
        c.text(&track.title, 14.0, 78.0, 13.0, Semibold, ON, 0.0, 120.0);
        c.text(&track.artist, 14.0, 94.0, 11.0, Regular, DIM, 0.0, 120.0);
        return c;
    }
    c.cover(13, 13, 41, track.cover.as_deref());
    let (first, second) = wrap(&track.title, 14.0, Semibold, 112.0);
    c.text(first, 149.0, 29.0, 14.0, Semibold, ON, 0.0, 112.0);
    c.text(second, 149.0, 45.0, 14.0, Semibold, ON, 0.0, 112.0);
    c.text(&track.artist, 149.0, if second.is_empty() { 45.0 } else { 61.0 }, 12.0, Regular, DIM, 0.0, 112.0);

    controls(&mut c, 205.0, 119.0, 16.0, 41.25, track.playing);

    c.pill(275.0, 13.0, 22.0, 122.0, INNER, 0x232327);
    let level = (22.0 + 100.0 * track.volume.unwrap_or(0.0)).round();
    c.pill(275.0, 135.0 - level, 22.0, level, INNER, if track.volume.is_some() { ON } else { 0x4a4a51 });
    c.speaker(279.0, 115.0, 0x0a0a0b);
    c
}

/// Précédent, lecture ou pause, suivant ; `apart` les sépare.
fn controls(c: &mut Canvas, x: f32, y: f32, r: f32, apart: f32, playing: bool) {
    let (back, next) = (x - apart, x + apart);
    c.rect(back - 6.25, y - 5.2, 2.0, 10.4, ON);
    c.triangle(back + 6.25, y, -9.0, 5.2, ON);
    c.disc(x, y, r, 0x2b2b30);
    if playing {
        c.rect(x - 5.5, y - 6.0, 3.6, 12.0, ON);
        c.rect(x + 1.9, y - 6.0, 3.6, 12.0, ON);
    } else {
        c.triangle(x - 4.5, y, 11.0, 6.2, ON);
    }
    c.triangle(next - 6.25, y, 9.0, 5.2, ON);
    c.rect(next + 4.25, y - 5.2, 2.0, 10.4, ON);
}

pub fn music(base: &Canvas, track: &Track, now: i64) -> Canvas {
    let mut c = base.clone();
    // Départ et pas des points, leur hauteur, et celle des durées.
    let (x, step, y, below) = if base.w > 148 { (151.5, 6.28, 76.5, 95.0) } else { (16.5, 6.75, 111.0, 131.0) };
    let time = (track.duration > 0).then(|| (track.position_at(now), track.duration));
    let head = time.map(|(p, d)| (p * 18 / d).min(17));
    for i in 0..18 {
        let r = if Some(i) == head { 2.5 } else { 2.0 };
        c.disc(x + i as f32 * step, y, r, if head.is_some_and(|h| i <= h) { ON } else { OFF });
    }
    if let Some((p, d)) = time {
        let (p, d) = (p / 1000, d / 1000);
        let left = (d - p).max(0);
        c.text(&format!("{}:{:02}", p / 60, p % 60), x - 2.5, below, 11.0, Regular, DIM, 0.0, 60.0);
        c.text(&format!("-{}:{:02}", left / 60, left % 60), x + 17.0 * step + 2.5, below, 11.0, Regular, DIM, 1.0, 60.0);
    }
    c
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sky {
    Clear,
    Partly,
    Cloud,
    Fog,
    Rain,
    Snow,
    Storm,
}

/// Dessin et libellé pour un code météo de l'OMM.
pub fn sky(code: i32, night: bool) -> (Sky, &'static str) {
    let (sky, name) = match code {
        0 if night => (Sky::Clear, ("Ciel clair", "Clear sky")),
        0 => (Sky::Clear, ("Grand soleil", "Sunny")),
        1 => (Sky::Clear, ("Peu nuageux", "Mostly clear")),
        2 => (Sky::Partly, ("Éclaircies", "Partly cloudy")),
        45 | 48 => (Sky::Fog, ("Brouillard", "Fog")),
        51..=57 => (Sky::Rain, ("Bruine", "Drizzle")),
        61..=65 => (Sky::Rain, ("Pluie", "Rain")),
        66 | 67 => (Sky::Rain, ("Pluie verglaçante", "Freezing rain")),
        71..=77 => (Sky::Snow, ("Neige", "Snow")),
        80..=82 => (Sky::Rain, ("Averses", "Showers")),
        85 | 86 => (Sky::Snow, ("Averses de neige", "Snow showers")),
        95..=99 => (Sky::Storm, ("Orage", "Thunderstorm")),
        _ => (Sky::Cloud, ("Couvert", "Cloudy")),
    };
    (sky, say(name))
}

/// Prochain changement de temps, à cette heure-là.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Next {
    /// Il ne pleut pas, et rien n'est prévu.
    Dry,
    /// Pluie, neige ou orage à venir.
    Falls(Sky, i64),
    Stops(i64),
    /// Il pleut, et cela dure.
    Lasts,
}

impl Next {
    fn text(self) -> String {
        match self {
            Self::Dry => t("pas de pluie prévue", "no rain expected").into(),
            Self::Falls(sky, hour) => {
                let what = match sky {
                    Sky::Snow => t("neige", "snow"),
                    Sky::Storm => t("orage", "storm"),
                    _ => t("pluie", "rain"),
                };
                tf!("{what} à {hour} h", "{what} at {hour}:00")
            }
            Self::Stops(hour) => tf!("sec dès {hour} h", "dry from {hour}:00"),
            Self::Lasts => t("jusqu’à demain", "until tomorrow").into(),
        }
    }
}

pub struct Weather {
    pub degrees: i32,
    pub night: bool,
    /// Code de l'OMM, voir `sky`.
    pub code: i32,
    pub next: Next,
    /// Heure du premier relevé à venir, puis degrés et pluie ou neige, heure par heure.
    pub from: i64,
    pub hours: Vec<(i32, bool)>,
}

/// En large : la température des prochaines heures, en colonnes de points. Les heures de pluie sont plus claires.
fn hours(c: &mut Canvas, w: &Weather) {
    let list = &w.hours[..w.hours.len().min(HOURS)];
    let (Some(low), Some(high)) = (list.iter().map(|h| h.0).min(), list.iter().map(|h| h.0).max()) else { return };
    c.text(&format!("min {low}°"), 166.0, 27.0, 12.0, Regular, DIM, 0.0, 64.0);
    c.text(&format!("max {high}°"), 294.0, 27.0, 12.0, Regular, ON, 1.0, 64.0);
    for (i, (degrees, wet)) in list.iter().enumerate() {
        let x = 169.0 + i as f32 * 7.2;
        // De deux à dix points : même la plus froide se voit.
        let top = 2 + ((degrees - low) * 8 + (high - low) / 2) / (high - low).max(1);
        for row in 0..10 {
            let (r, color) = match top - 1 - row {
                0 => (2.4, ON),
                1.. if *wet => (2.2, 0x9a9aa2),
                1.. => (1.8, 0x4a4a51),
                _ => (0.7, OFF),
            };
            c.disc(x, 109.0 - row as f32 * 7.2, r, color);
        }
        if i % 6 == 0 {
            c.text(&tf!("{} h", "{}:00", (w.from + i as i64) % 24), x - 3.0, 134.0, 11.0, Regular, DIM, 0.0, 40.0);
        }
    }
}

pub const HOURS: usize = 18;

/// `city` : une ville est choisie.
pub fn weather(w: Option<&Weather>, city: bool, wide: bool) -> Canvas {
    let mut c = card(wide);
    let Some(w) = w else {
        (0..171).for_each(|i| c.disc(20.0 + (i % 19) as f32 * 6.0, 14.0 + (i / 19) as f32 * 6.0, 0.7, OFF));
        c.digits("--", 18, 71, 5, 4, OFF);
        let (title, detail) = if city { (t("Météo", "Weather"), t("en attente du réseau", "waiting for network")) } else { (t("Choisis ta ville", "Choose your city"), t("clique ici", "click here")) };
        c.text(title, 18.0, 122.0, 12.0, Regular, ON, 0.0, 112.0);
        c.text(detail, 18.0, 136.0, 11.0, Regular, DIM, 0.0, 116.0);
        return c;
    };
    if wide {
        hours(&mut c, w);
    }
    let (sky, label) = sky(w.code, w.night);
    let wet = matches!(sky, Sky::Rain | Sky::Snow | Sky::Storm);
    let lift = if wet { 7.0 } else { 0.0 };
    // Densité du nuage, puis de l'astre, en chaque point de la grille.
    let cloud = |x: f32, y: f32, dx: f32, k: f32| {
        let blob = |cx: f32, cy: f32, r: f32| 1.0 - (x - cx - dx).hypot(y - cy + lift) / (r * k);
        if y > 58.0 - lift { 0.0 } else { blob(50.0, 48.0, 22.0).max(blob(76.0, 38.0, 27.0)).max(blob(101.0, 51.0, 20.0)) }
    };
    let star = |x: f32, y: f32, cx: f32, r: f32| {
        let disc = 1.0 - (x - cx).hypot(y - 36.0) / r;
        if w.night { if (x - cx - r * 0.5).hypot(y - 36.0 + r * 0.35) < r * 0.74 { 0.0 } else { disc * 1.5 } } else { disc * 1.6 }
    };
    for row in 0..9 {
        for col in 0..19 {
            let (x, y) = (20.0 + col as f32 * 6.0, 14.0 + row as f32 * 6.0);
            let (v, front) = match sky {
                Sky::Clear => (star(x, y, 74.0, 25.0), 0.0),
                Sky::Partly => (star(x, y, 98.0, 21.0), cloud(x, y + 2.0, -12.0, 0.92)),
                Sky::Fog => (if row % 2 == 0 { 0.55 - ((x - 74.0) / 74.0).powi(2) + (col * 7 + row * 5) as f32 % 4.0 * 0.05 } else { 0.0 }, 0.0),
                _ => (0.0, cloud(x, y, 0.0, 1.0)),
            };
            let v = if front > 0.0 { front } else { v };
            let bolt = sky == Sky::Storm && matches!((col, row), (10, 3) | (9, 4) | (10, 4) | (8..=9, 5) | (8..=11, 6) | (9..=10, 7) | (9, 8));
            let drop = wet && row >= 7 && (26.0..=122.0).contains(&x);
            if bolt {
                c.disc(x, y, 2.9, ON);
            } else if v > 0.0 {
                let color = if front > 0.0 && matches!(sky, Sky::Partly | Sky::Storm) { 0x9a9aa2 } else if v > 0.3 { ON } else { 0x9a9aa2 };
                c.disc(x, y, (1.0 + v * 3.4).min(2.7), color);
            } else if drop && sky == Sky::Snow && (col + row) % 2 == 0 {
                c.disc(x, y, 1.5, ON);
            } else if drop && sky != Sky::Snow && (col + row) % 3 == 0 {
                c.disc(x, y, 1.9, 0x9a9aa2);
            } else {
                c.disc(x, y, 0.7, OFF);
            }
        }
    }
    c.digits(&format!("{}°", w.degrees), 18, 71, 5, 4, ON);
    c.text(label, 18.0, 122.0, 12.0, Regular, ON, 0.0, 112.0);
    c.text(&w.next.text(), 18.0, 136.0, 11.0, Regular, DIM, 0.0, 112.0);
    c
}

pub fn header(c: &mut Canvas, title: &str, detail: &str) {
    let right = c.w as f32 - 16.0;
    c.text(title, 16.0, 27.0, 13.0, Semibold, ON, 0.0, 140.0);
    c.text(detail, right, 27.0, 12.0, Regular, DIM, 1.0, 160.0);
}

/// Une ligne à deux niveaux ; `top` est le haut du bloc de 28 px.
fn two_lines(c: &mut Canvas, x: f32, top: f32, max: f32, title: &str, detail: &str) {
    c.text(title, x, top + 11.0, 12.0, Semibold, ON, 0.0, max);
    c.text(detail, x, top + 24.5, 11.0, Regular, DIM, 0.0, max);
}

/// Un message à la place du contenu, sur deux ou trois lignes selon la largeur.
pub fn message(c: &mut Canvas, title: &str, detail: &str) {
    let max = c.w as f32 - 32.0;
    let (first, second) = wrap(detail, 11.0, Regular, max);
    two_lines(c, 16.0, 70.0, max, title, first);
    c.text(second, 16.0, 109.0, 11.0, Regular, DIM, 0.0, max);
}

/// Étiquette calée à droite. Renvoie sa largeur.
fn tag(c: &mut Canvas, top: f32, text: &str, bright: bool) -> f32 {
    let w = (measure(text, 11.0, Semibold) + 16.0).ceil();
    let right = c.w as f32 - 16.0;
    c.pill(right - w, top, w, 18.0, 9.0, if bright { ON } else { 0x2b2b30 });
    c.text(text, right - w / 2.0, top + 13.0, 11.0, Semibold, if bright { 0x0a0a0b } else { ON }, 0.5, 100.0);
    w
}

#[derive(Default)]
pub enum Agenda {
    /// Aucun lien enregistré.
    #[default]
    Missing,
    /// Lien connu, premier relevé pas encore arrivé.
    Waiting,
    /// Événements des sept prochains jours, et le service qui refuse son lien s'il y en a un.
    Ready(Vec<Event>, Option<&'static str>),
}

pub fn clock_text(t: i64) -> String {
    format!("{}:{:02}", t.rem_euclid(1440) / 60, t % 60)
}

fn delay(minutes: i64) -> String {
    match minutes {
        ..60 => tf!("dans {} min", "in {} min", minutes.max(1)),
        _ => tf!("dans {} h {:02}", "in {} h {:02}", minutes / 60, minutes % 60),
    }
}

/// Titre d'un rendez-vous ; certains n'en ont pas.
fn title(e: &Event) -> &str {
    if e.title.is_empty() { t("Sans titre", "Untitled") } else { &e.title }
}

fn hours_text(e: &Event) -> String {
    if e.all_day { t("Toute la journée", "All day").into() } else { tf!("{} à {}", "{} to {}", clock_text(e.start), clock_text(e.end)) }
}

/// Rendez-vous encore à venir ou en cours, dans l'ordre de la carte.
fn upcoming(events: &[Event], now: i64) -> Vec<&Event> {
    let today = now.div_euclid(1440);
    let mut next: Vec<&Event> = events.iter().filter(|e| e.end > now || e.start >= now).collect();
    // À jour égal, les rendez-vous à heure fixe passent avant ceux qui durent toute la journée.
    next.sort_by_key(|e| (e.start.max(today * 1440).div_euclid(1440), e.all_day, e.start));
    next
}

/// Page de l'agenda du rendez-vous à cette hauteur ; ailleurs sur la carte, celle du prochain.
pub fn agenda_hit(state: &Agenda, now: i64, y: i32, wide: bool) -> Option<&'static str> {
    let Agenda::Ready(events, _) = state else { return None };
    let next = upcoming(events, now);
    next.get(usize::from(wide && y >= 104)).or(next.first()).map(|e| e.home)
}

/// `now` : minutes locales depuis 1970, comme dans `agenda::Event`.
pub fn agenda(state: &Agenda, now: i64, wide: bool) -> Canvas {
    let mut c = card(wide);
    let today = now.div_euclid(1440);
    let empty = Vec::new();
    let (events, refused) = if let Agenda::Ready(e, refused) = state { (e, *refused) } else { (&empty, None) };
    let timed: Vec<&Event> = events.iter().filter(|e| !e.all_day && e.start < (today + 1) * 1440 && e.end > today * 1440).collect();

    // La journée de 8 h à 22 h, une colonne par quart d'heure, ou par demi-heure sur une petite carte.
    let (count, long, step, small) = if wide { (56, 15, 4.98, 1.0) } else { (28, 30, 4.16, 0.8) };
    let cursor = ((now - today * 1440 - 480).div_euclid(long)).clamp(0, count - 1);
    for i in 0..count {
        let t = today * 1440 + 480 + i * long;
        let busy = timed.iter().any(|e| t < e.end && t + long > e.start);
        let (r, color) = match () {
            _ if i == cursor => (2.0 * small, HOT),
            _ if busy => (2.0 * small, if t < now { 0x77777f } else { ON }),
            _ => (small, 0x3a3a40),
        };
        (0..4).for_each(|row| c.disc(18.0 + i as f32 * step, 41.5 + row as f32 * 5.0, r, color));
    }

    let missing = match state {
        Agenda::Missing => Some((t("Aucun agenda relié", "No calendar linked"), t("à relier dans les paramètres", "link one in the settings"))),
        Agenda::Waiting => Some((t("Agenda", "Calendar"), t("en attente du réseau", "waiting for the network"))),
        Agenda::Ready(..) => None,
    };
    if let Some((title, detail)) = missing {
        header(&mut c, t("Agenda", "Calendar"), "");
        message(&mut c, title, detail);
        return c;
    }

    let next = upcoming(events, now);
    let detail = match timed.iter().find(|e| e.end > now || e.start >= now) {
        _ if refused.is_some() => tf!("{} à relier", "{} to relink", refused.unwrap_or_default()),
        Some(e) if e.start <= now => t("en cours", "now").into(),
        Some(e) => delay(e.start - now),
        None if timed.is_empty() => t("rien aujourd’hui", "nothing today").into(),
        None => t("journée finie", "done for today").to_owned(),
    };
    header(&mut c, t("Agenda", "Calendar"), if wide { &detail } else { "" });
    if next.is_empty() {
        let (title, detail) = match refused {
            Some(_) => (t("Agenda illisible", "Link refused"), t("Clique ici pour le relier de nouveau", "Click here to link it again")),
            None => (t("Rien de prévu", "Nothing planned"), t("sur les sept prochains jours", "in the next seven days")),
        };
        message(&mut c, title, detail);
    }
    if !wide {
        // Un seul rendez-vous, avec la place de le lire.
        if let Some(e) = next.first() {
            let day = e.start.div_euclid(1440).max(today);
            let (first, second) = wrap(title(e), 13.0, Semibold, 116.0);
            let near = refused.is_some() || day == today && !e.all_day;
            let when = if near { detail } else { [t("Aujourd’hui", "Today"), t("Demain", "Tomorrow"), day_name(agenda::weekday(day))][(day - today).min(2) as usize].into() };
            c.text(&when, 16.0, 81.0, 11.0, Regular, if refused.is_some() { HOT } else { DIM }, 0.0, 116.0);
            c.text(first, 16.0, 98.0, 13.0, Semibold, ON, 0.0, 116.0);
            c.text(second, 16.0, 114.0, 13.0, Semibold, ON, 0.0, 116.0);
            c.text(&hours_text(e), 16.0, if second.is_empty() { 114.0 } else { 131.0 }, 11.0, Regular, DIM, 0.0, 116.0);
        }
        return c;
    }
    for (i, e) in next.iter().take(2).enumerate() {
        let top = 70.0 + i as f32 * 34.0;
        let day = e.start.div_euclid(1440).max(today);
        let title = match day - today {
            0 => title(e).to_owned(),
            1 => tf!("Demain, {}", "Tomorrow, {}", title(e)),
            _ => format!("{}, {}", day_name(agenda::weekday(day)), title(e)),
        };
        let label = if e.all_day { t("Jour", "Day").into() } else { clock_text(e.start) };
        let w = tag(&mut c, top + 5.0, &label, day == today && !e.all_day);
        two_lines(&mut c, 16.0, top, 268.0 - w, &title, &hours_text(e));
    }
    c
}

/// Notifications d'une même application, la plus récente servant d'aperçu.
#[derive(Clone, PartialEq, Debug)]
pub struct Group {
    pub name: String,
    pub logo: Logo,
    /// Navigateur par lequel ce site est passé.
    pub from: Option<String>,
    pub text: String,
    pub ids: Vec<u32>,
    /// Ce qu'on ouvre au clic.
    pub open: String,
}

const ROWS: usize = 3;

/// En étroit : le nom et le nombre, sans l'aperçu du message.
pub fn notifications(groups: &[Group], wide: bool) -> Canvas {
    let mut c = card(wide);
    let total: usize = groups.iter().map(|g| g.ids.len()).sum();
    header(&mut c, "Notifications", &if wide { tf!("{total} en attente", "{total} waiting") } else { String::new() });
    if groups.is_empty() {
        message(&mut c, t("Rien de nouveau", "Nothing new"), t("Les prochaines arriveront ici", "New ones will show up here"));
    }
    for (i, g) in groups.iter().take(ROWS).enumerate() {
        let top = 39 + i as i32 * 33;
        let w = tag(&mut c, top as f32 + 7.5, &g.ids.len().to_string(), true);
        c.logo(&g.logo, 16, top + 9, ON);
        if wide {
            two_lines(&mut c, 42.0, top as f32 + 2.5, 242.0 - w, &g.name, &g.text);
        } else {
            c.text(&g.name, 39.0, top as f32 + 20.5, 12.0, Semibold, ON, 0.0, 87.0 - w);
        }
    }
    c
}

pub fn notification_hit(y: i32) -> Option<usize> {
    (y >= 39).then(|| (y - 39) as usize / 33).filter(|i| *i < ROWS)
}

pub struct GitHub {
    /// Niveaux 0 à 4, du lundi le plus ancien à aujourd'hui, par colonnes de sept jours.
    pub levels: Vec<u8>,
    pub today: u32,
    pub login: String,
}

/// Semaines montrées par une carte large ; une petite s'arrête à onze.
pub const WEEKS: usize = 26;

/// Jours d'affilée avec au moins une contribution ; aujourd'hui peut encore être vide.
fn streak(levels: &[u8]) -> usize {
    let past = levels.strip_suffix(&[0]).unwrap_or(levels);
    past.iter().rev().take_while(|l| **l > 0).count()
}

pub fn github(g: Option<&GitHub>, wide: bool) -> Canvas {
    let mut c = card(wide);
    let weeks = if wide { WEEKS } else { 11 };
    let levels = g.map(|g| &g.levels[g.levels.len().div_ceil(7).saturating_sub(weeks) * 7..]);
    for i in 0..weeks * 7 {
        let level = match levels {
            Some(levels) => levels.get(i).copied(),
            None => Some(0),
        };
        let Some(level) = level else { break };
        let today = levels.is_some_and(|l| i + 1 == l.len());
        let (r, color): (f32, u32) = [(1.1, 0x3a3a40), (1.8, 0x6b6b73), (2.4, 0xa0a0a8), (3.0, 0xd0d0d6), (3.6, ON)][level.min(4) as usize];
        c.disc(21.0 + (i / 7) as f32 * 10.5, 21.0 + (i % 7) as f32 * 8.0, if today { r.max(2.0) } else { r }, if today { HOT } else { color });
    }
    c.digits(&g.map_or("--".into(), |g| g.today.to_string()), 18, 84, 5, 4, if g.is_some() { ON } else { OFF });
    c.text(if wide { t("contributions aujourd’hui", "contributions today") } else { "contributions" }, 18.0, 133.0, 12.0, Regular, DIM, 0.0, if wide { 170.0 } else { 112.0 });
    if let Some(days) = g.filter(|_| wide).map(|g| streak(&g.levels)).filter(|d| *d > 1) {
        c.text(&tf!("{days} jours", "{days} days"), 292.0, 115.0, 15.0, Semibold, ON, 1.0, 90.0);
        c.text(t("d’affilée", "in a row"), 292.0, 133.0, 12.0, Regular, DIM, 1.0, 90.0);
    }
    c
}

/// Une ligne du détail d'une IA : une limite avec sa part consommée, ou une somme.
struct Line {
    name: &'static str,
    value: String,
    part: Option<u32>,
    until: String,
}

/// Part consommée à l'instant `now` (minutes locales) : une limite expirée repart de zéro.
fn part(w: &Window, now: i64) -> u32 {
    if now >= w.reset { 0 } else { w.used }
}

/// La limite la plus entamée : c'est elle qui bloquera la première.
fn peak(state: &State, now: i64) -> Option<(&'static str, u32)> {
    state.usage.as_ref()?.windows.iter().map(|w| (w.span.name(), part(w, now))).max_by_key(|(_, p)| *p)
}

fn lines(usage: &Usage, now: i64) -> Vec<Line> {
    let window = |w: &Window| Line { name: w.span.name(), value: percent(part(w, now)), part: Some(part(w, now)), until: until(w, now) };
    let money = usage.money.iter().map(|m| Line { name: if m.left { t("Reste", "Left") } else { t("Ce mois", "This month") }, value: price(m), part: None, until: String::new() });
    usage.windows.iter().map(window).chain(money).collect()
}

pub fn percent(part: u32) -> String {
    tf!("{part} %", "{part}%")
}

/// « 14,20 » ou « 1 240 » : les centimes ne comptent plus au-delà de cent.
fn amount(n: f64) -> String {
    let (point, thousands, million) = t((',', ' ', " M"), ('.', ',', "M"));
    let cents = (n * 100.0).round() as i64;
    let sign = if cents < 0 { "-" } else { "" };
    match cents.abs() {
        c @ ..10_000 => format!("{sign}{}{point}{:02}", c / 100, c % 100),
        c => match (c + 50) / 100 {
            n @ ..1000 => format!("{sign}{n}"),
            n @ ..1_000_000 => format!("{sign}{}{thousands}{:03}", n / 1000, n % 1000),
            n => format!("{sign}{}{million}", n / 1_000_000),
        },
    }
}

fn price(m: &Money) -> String {
    let (amount, sign) = (amount(m.amount), m.sign);
    match amount.strip_prefix('-') {
        _ if !english() => format!("{amount} {sign}"),
        Some(debt) => format!("-{sign}{debt}"),
        None => format!("{sign}{amount}"),
    }
}

/// « jusqu'à 17:40 », « jusqu'à lundi 9:00 », ou une date si c'est plus loin. Rien si la limite n'a pas commencé ou vient de finir.
fn until(w: &Window, now: i64) -> String {
    let day = w.reset.div_euclid(1440);
    match w.reset.saturating_sub(now) {
        _ if w.reset == i64::MAX => String::new(),
        ..=0 => String::new(),
        _ if matches!(w.span, Span::Session | Span::Day) => tf!("jusqu’à {}", "until {}", clock_text(w.reset)),
        ..=10_080 => {
            let (day, time) = (day_name(agenda::weekday(day)), clock_text(w.reset));
            if english() { format!("until {day} {time}") } else { format!("jusqu’à {} {time}", day.to_lowercase()) }
        },
        _ => {
            let (_, month, day) = agenda::date(day);
            let (month, first) = (month_name(month), if day == 1 { "er" } else { "" });
            if english() { format!("until {day} {month}") } else { format!("jusqu’au {day}{first} {month}") }
        }
    }
}

fn legend(m: &Money) -> &'static str {
    if m.left { t("restants", "left") } else { t("ce mois", "this month") }
}

/// Une IA en deux mots : sa limite la plus entamée, ou sa somme.
pub fn summary(usage: &Usage, now: i64) -> String {
    let limit = usage.windows.iter().map(|w| (part(w, now), w.span.name())).max_by_key(|(p, _)| *p).map(|(p, name)| tf!("{name} : {}", "{name}: {}", percent(p)));
    let money = usage.money.iter().map(|m| format!("{} {}", price(m), legend(m)));
    limit.into_iter().chain(money).collect::<Vec<_>>().join(", ")
}

/// Ce qui empêche de lire une IA, ou l'attente du premier relevé.
fn trouble(state: &State) -> (&'static str, u32) {
    match state.failure {
        Some(Failure::Refused) => (t("clé refusée", "key refused"), HOT),
        Some(_) => (t("ne répond pas", "no response"), DIM),
        None => (t("lecture…", "reading…"), DIM),
    }
}

fn heat(part: Option<u32>) -> u32 {
    if part.is_some_and(|p| p >= 80) { HOT } else { ON }
}

/// Une part en points, de la couleur `color`.
pub fn bar(c: &mut Canvas, x: f32, y: f32, w: f32, r: f32, part: Option<u32>, color: u32) {
    let count = (w / 7.1) as u32;
    let step = (w - 2.0 * r - 0.4) / (count - 1) as f32;
    for dot in 0..count {
        let lit = part.is_some_and(|p| dot * 100 < p * count);
        c.disc(x + r + 0.2 + dot as f32 * step, y, r, if lit { color } else { OFF });
    }
}

/// Une limite sur trois niveaux : sa part, sa barre, et l'heure où elle repart de zéro.
fn gauge(c: &mut Canvas, x: f32, top: f32, line: &Line, end: f32) {
    c.text(line.name, x, top + 13.0, 13.0, Semibold, ON, 0.0, 70.0);
    c.text(&line.value, x + 128.0, top + 13.0, 13.0, Semibold, heat(line.part), 1.0, 80.0);
    if line.part.is_some() {
        bar(c, x, top + 27.0, 128.0, 2.3, line.part, heat(line.part));
    }
    c.text(&line.until, x, top + end, 11.0, Regular, DIM, 0.0, 128.0);
}

/// Une somme en grand, avec sa légende.
fn sum(c: &mut Canvas, x: f32, y: f32, m: &Money, max: i32) {
    let text = amount(m.amount).replace(t(' ', ','), "");
    let cells: i32 = text.chars().map(|ch| match ch { '.' => 2, ',' => 3, '-' => 4, _ => 6 }).sum::<i32>() - 1;
    let step = [4, 3].into_iter().find(|s| cells * s <= max).unwrap_or(2);
    match text.ends_with('M') {
        true => c.text(&price(m), x, y + 24.0, 22.0, Semibold, ON, 0.0, max as f32),
        false => c.digits(&text, x as i32, y as i32 + (4 - step) * 4, step, step - 1, ON),
    }
    c.text(&format!("{} {}", m.sign, legend(m)), x, y + 50.0, 12.0, Regular, DIM, 0.0, max as f32);
}

/// Deux anneaux, la première limite dehors et la suivante dedans, avec la part de la première au milieu.
fn rings(c: &mut Canvas, name: &str, parts: &[Option<u32>]) {
    let mut ring = |n: u32, radius: f32, r: f32, part: Option<u32>, color: u32| {
        let part = part.unwrap_or(0);
        for i in 0..n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let lit = (i * 100) < part * n;
            c.disc(74.0 + radius * a.cos(), 74.0 + radius * a.sin(), r, if !lit { OFF } else if part >= 80 { HOT } else { color });
        }
    };
    let first = parts.first().copied().flatten();
    ring(48, 61.0, 2.2, first, ON);
    if let Some(second) = parts.get(1) {
        ring(40, 51.0, 1.7, *second, DIM);
    }
    let (text, width) = match first {
        Some(p) => (p.to_string(), p.to_string().len() as i32 * 24 - 4),
        None => ("--".into(), 28),
    };
    c.digits(&text, 74 - width / 2 - if first.is_some() { 5 } else { 0 }, 56, 4, 3, if first.is_some() { ON } else { OFF });
    if first.is_some() {
        c.text("%", (74 + width / 2) as f32 - 1.0, 83.0, 12.0, Regular, DIM, 0.0, 20.0);
    }
    c.text(name, 74.0, 102.0, 12.0, Regular, DIM, 0.5, 80.0);
}

/// Rangées par colonne, leur hauteur, et le haut de la première.
pub fn rows(count: usize, wide: bool) -> (usize, f32, f32) {
    match if wide { count.div_ceil(2) } else { count } {
        ..=2 => (2, 62.0, 16.0),
        3 => (3, 41.0, 18.0),
        _ => (4, 31.0, 15.0),
    }
}

/// Les IA qui tiennent sur la carte. Une petite montre les quatre plus entamées, sans changer leur ordre.
fn fitting<'a>(shown: &[(usize, &'a State)], now: i64, wide: bool) -> Vec<(usize, &'a State)> {
    let mut list = shown.to_vec();
    if !wide && list.len() > 4 {
        list.sort_by_key(|(_, s)| std::cmp::Reverse(peak(s, now).map(|(_, p)| p)));
        list.truncate(4);
        list.sort_by_key(|(i, _)| *i);
    }
    list
}

/// Un nom, sa valeur et sa barre, serrés selon la place. Renvoie la taille du texte et le milieu de la barre.
#[allow(clippy::too_many_arguments)]
pub fn meter(c: &mut Canvas, x: f32, top: f32, w: f32, pitch: f32, name: &str, value: &str, color: u32, part: Option<u32>) -> (f32, f32) {
    let (size, base, under, r) = match pitch as i32 {
        62 => (13.0, 13.0, 27.0, 2.3),
        41 => (13.0, 12.0, 25.0, 2.1),
        _ => (12.0, 11.0, 21.5, 1.7),
    };
    c.text(name, x, top + base, size, Semibold, ON, 0.0, w - measure(value, size, Semibold) - 6.0);
    c.text(value, x + w, top + base, size, Semibold, color, 1.0, w);
    if part.is_some() {
        bar(c, x, top + under, w, r, part, color);
    }
    (size, top + under)
}

/// Une IA parmi d'autres : son nom, sa limite la plus entamée, et la barre qui va avec.
fn row(c: &mut Canvas, x: f32, top: f32, w: f32, pitch: f32, (source, state): (usize, &State), now: i64) {
    let (peak, money) = (peak(state, now), state.usage.as_ref().and_then(|u| u.money.as_ref()));
    let value = match (peak, money) {
        (Some((_, p)), _) => percent(p),
        (None, Some(m)) => price(m),
        (None, None) => "--".into(),
    };
    let color = if peak.is_none() && money.is_none() { DIM } else { heat(peak.map(|(_, p)| p)) };
    let (size, under) = meter(c, x, top, w, pitch, SOURCES[source].name, &value, color, peak.map(|(_, p)| p));
    match (peak, money) {
        (Some((name, _)), _) => {
            if pitch > 60.0 {
                c.text(name, x, top + 44.0, 11.0, Regular, DIM, 0.0, w);
            }
        }
        (None, Some(m)) => c.text(legend(m), x + w, under + 3.0, size - 2.0, Regular, DIM, 1.0, w),
        (None, None) => {
            let (text, color) = trouble(state);
            c.text(text, x, under + 3.0, size - 2.0, Regular, color, 0.0, w);
        }
    }
}

/// Les IA montrées (voir `usage::shown`), à la minute locale `now` : une seule prend toute la place, plusieurs se partagent la carte.
pub fn ai(shown: &[(usize, &State)], now: i64, wide: bool) -> Canvas {
    let mut c = card(wide);
    let list = fitting(shown, now, wide);
    match list[..] {
        [] => message(&mut c, t("Aucune IA", "No AI yet"), t("Relie celles que tu utilises.", "Link the ones you use.")),
        [(source, State { failure: Some(Failure::Refused), .. })] => message(&mut c, SOURCES[source].name, t("Clé refusée. Clique pour la remplacer.", "Key refused. Click to replace it.")),
        [(source, state)] => {
            let name = SOURCES[source].name;
            let none = Usage::default();
            let usage = state.usage.as_ref().unwrap_or(&none);
            match (&usage.windows[..], &usage.money) {
                ([], Some(m)) => {
                    c.text(name, 16.0, 27.0, 13.0, Semibold, ON, 0.0, 116.0);
                    sum(&mut c, 16.0, 62.0, m, 116);
                    if wide {
                        let (title, detail) = if m.left { (t("Crédit restant", "Credit left"), t("sur ton compte", "on your account")) } else { (t("Dépensé", "Spent"), t("depuis le 1er du mois", "since the 1st")) };
                        two_lines(&mut c, 166.0, 60.0, 128.0, title, detail);
                    }
                }
                ([], None) => {
                    rings(&mut c, name, &[None, None]);
                    if wide {
                        c.text(trouble(state).0, 166.0, 78.0, 12.0, Regular, DIM, 0.0, 128.0);
                    }
                }
                (windows, _) => {
                    rings(&mut c, name, &windows.iter().map(|w| Some(part(w, now))).collect::<Vec<_>>());
                    let lines = lines(usage, now);
                    let first = if lines.len() == 1 { 45.0 } else { 14.0 };
                    for (i, line) in lines.iter().take(2).enumerate().filter(|_| wide) {
                        gauge(&mut c, 166.0, first + i as f32 * 62.0, line, 46.0);
                    }
                }
            }
        }
        // Deux IA en large : toutes leurs limites y tiennent.
        [_, _] if wide => {
            for (i, (source, state)) in list.iter().enumerate() {
                let x = 16.0 + i as f32 * 150.0;
                c.text(SOURCES[*source].name, x, 27.0, 13.0, Semibold, DIM, 0.0, 128.0);
                match &state.usage {
                    Some(Usage { windows, money: Some(m) }) if windows.is_empty() => sum(&mut c, x, 62.0, m, 128),
                    Some(usage) => lines(usage, now).iter().take(2).enumerate().for_each(|(i, line)| gauge(&mut c, x, 38.0 + i as f32 * 50.0, line, 42.0)),
                    None => {
                        let (text, color) = trouble(state);
                        c.text(text, x, 51.0, 12.0, Regular, color, 0.0, 128.0);
                    }
                }
            }
        }
        _ => {
            let (per, pitch, first) = rows(list.len(), wide);
            for (i, item) in list.into_iter().enumerate() {
                let (x, w) = if wide { (16.0 + (i / per) as f32 * 150.0, 128.0) } else { (16.0, 116.0) };
                row(&mut c, x, first + (i % per) as f32 * pitch, w, pitch, item, now);
            }
        }
    }
    c
}

/// L'IA sous la souris.
pub fn ai_hit(shown: &[(usize, &State)], now: i64, x: i32, y: i32, wide: bool) -> Option<usize> {
    let list = fitting(shown, now, wide);
    let right = usize::from(wide && x >= 155);
    let at = match list.len() {
        ..=1 => 0,
        2 if wide => right,
        n => {
            let (per, pitch, first) = rows(n, wide);
            right * per + (((y as f32 - first + 5.0) / pitch).max(0.0) as usize).min(per - 1)
        }
    };
    list.get(at).map(|(source, _)| *source)
}

/// La carte ne dit pas tout : le détail se montre au passage de la souris.
pub fn ai_brief(count: usize, wide: bool) -> bool {
    if wide { count > 2 } else { count > 0 }
}

/// Le détail de chaque IA : toutes ses limites, et quand elles repartent de zéro.
pub fn ai_details(shown: &[(usize, &State)], now: i64) -> Canvas {
    const W: f32 = 356.0;
    let all: Vec<(&str, &State, Vec<Line>)> = shown.iter().map(|(i, s)| (SOURCES[*i].name, *s, s.usage.as_ref().map_or(Vec::new(), |u| lines(u, now)))).collect();
    // Une somme seule se lit à côté du nom.
    let alone = |lines: &[Line]| matches!(lines, [Line { part: None, .. }]);
    let height = |lines: &[Line]| if alone(lines) { 30.0 } else { 30.0 + lines.len() as f32 * 20.0 };
    let mut c = Canvas::card(W as i32, 12 + all.iter().map(|(_, _, l)| height(l)).sum::<f32>() as i32);
    let mut top = 6.0;
    for (i, (name, state, lines)) in all.iter().enumerate() {
        if i > 0 {
            c.rect(16.0, top, W - 32.0, 1.0, 0x1d1d20);
        }
        let base = top + 20.0;
        c.text(name, 16.0, base, 13.0, Semibold, ON, 0.0, 120.0);
        let (note, color) = match (&state.usage, state.failure) {
            (Some(_), None) => ("", DIM),
            (Some(_), _) => (t("ne répond plus, dernier relevé connu", "no response, last known reading"), DIM),
            _ => trouble(state),
        };
        if alone(lines) {
            let value = &lines[0].value;
            c.text(value, W - 16.0, base, 13.0, Semibold, ON, 1.0, 120.0);
            let label = if note.is_empty() { lines[0].name } else { t("Dernier relevé connu", "Last known reading") };
            c.text(label, W - 24.0 - measure(value, 13.0, Semibold), base, 11.0, Regular, DIM, 1.0, 150.0);
        } else {
            c.text(note, W - 16.0, base, 11.0, Regular, color, 1.0, 220.0);
            for (n, line) in lines.iter().enumerate() {
                let y = base + 20.0 + n as f32 * 20.0;
                c.text(line.name, 16.0, y, 12.0, Regular, DIM, 0.0, 54.0);
                if line.part.is_some() {
                    bar(&mut c, 74.0, y - 4.0, 92.0, 2.1, line.part, heat(line.part));
                }
                c.text(&line.value, 212.0, y, 12.0, Semibold, heat(line.part), 1.0, 130.0);
                c.text(&line.until, W - 16.0, y, 11.0, Regular, DIM, 1.0, 120.0);
            }
        }
        top += height(lines);
    }
    c
}

/// Relevés d'exemple, pour la présentation.
fn demo_ai(now: i64) -> States {
    let mut all: States = std::array::from_fn(|_| State { usage: None, failure: Some(Failure::Missing) });
    let window = |span, used, after| Window { span, used, reset: now + after };
    all[0].receive(Ok(Usage { windows: vec![window(Span::Session, 42, 95), window(Span::Week, 61, 4 * 1440)], money: None }));
    all[1].receive(Ok(Usage { windows: vec![window(Span::Session, 18, 210), window(Span::Week, 27, 3 * 1440)], money: None }));
    all[4].receive(Ok(Usage { windows: Vec::new(), money: Some(Money { amount: 14.2, left: false, sign: '$' }) }));
    all
}

/// Morceau d'exemple ; sa pochette est un simple dégradé, du rose au bleu.
fn demo() -> Track {
    let cover = (0..COVER_CELLS as u32).map(|i| (255 - i / 41 * 5) << 16 | (90 + i % 41 * 3) << 8 | (150 + i / 41 * 2)).collect();
    Track { title: t("Nuit de marbre", "Marble Night").into(), artist: t("Les Cariatides", "The Caryatids").into(), cover: Some(cover), playing: true, position: 102_000, at: 1, stamp: 1, duration: 230_000, volume: Some(0.7) }
}

/// Carte remplie d'un exemple, pour la présentation : au premier lancement, rien n'est encore relié. `now` : minute locale.
pub fn example(card: usize, now: i64, wide: bool) -> Canvas {
    match card {
        MUSIC => {
            let t = demo();
            music(&music_base(&t, wide), &t, 1)
        }
        CLOCK => clock(&Moment { year: 2026, hour: 14, minute: 32, weekday: 2, day: 22, month: 12 }, wide),
        WEATHER => {
            let hours = [8, 9, 9, 8, 7, 6, 5, 5, 4, 4, 3, 3, 2, 2, 3, 4, 6, 8].map(|d| (d, false)).to_vec();
            weather(Some(&Weather { degrees: 8, night: false, code: 2, next: Next::Dry, from: 14, hours }), true, wide)
        }
        AGENDA => {
            // Le prochain rendez-vous est dans une demi-heure, ou à 9 h si la journée est finie.
            let (day, time) = (now.div_euclid(1440) * 1440, now.rem_euclid(1440));
            let next = match time {
                0..480 => day + 540,
                480..1080 => (now + 30).div_euclid(15) * 15,
                _ => day + 1440 + 540,
            };
            let event = |after: i64, long: i64, title: &str| Event { start: next + after, end: next + after + long, title: title.into(), all_day: false, home: Event::GOOGLE };
            agenda(&Agenda::Ready(vec![event(-150, 30, t("Appel", "Call")), event(0, 45, t("Point d’équipe", "Team meeting")), event(120, 30, t("Café avec Léa", "Coffee with Lea"))], None), now, wide)
        }
        NOTIFICATIONS => {
            let group = |name: &str, logo, text: &str, n: u32| Group { name: name.into(), logo: Logo::Known(logo), from: None, text: text.into(), ids: (0..n).collect(), open: String::new() };
            notifications(&[group("Discord", 0, t("Théo : tu montes une game ce soir ?", "Theo: up for a game tonight?"), 4), group("Slack", 1, t("Léa a posté la maquette dans #produit", "Lea posted the mockup in #product"), 12), group("Teams", 2, t("Marc : on décale ?", "Marc: can we push it back?"), 1)], wide)
        }
        GITHUB => {
            let mut n = 7u32;
            let mut level = || {
                n = n.wrapping_mul(1103515245).wrapping_add(12345);
                (n >> 16) as u8 % 5
            };
            github(Some(&GitHub { levels: (0..WEEKS * 7 - 4).map(|_| level()).collect(), today: 31, login: String::new() }), wide)
        }
        AI => ai(&shown(&demo_ai(now), &Asleep::default()), now, wide),
        POMODORO => pomodoro::example(now, wide),
        TODO => tasks::example(wide),
        PC => machine::Load::example().draw(wide),
        BATTERIES => machine::draw(&machine::example(), wide),
        _ => year::draw(now.div_euclid(1440), None, wide),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::lang::Lang;
    use crate::usage::Answer;

    /// Les images anglaises ont le même nom, suivi de « -en ».

    pub fn save(name: &str, c: &Canvas) {
        let mut out = format!("P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n", c.pw, c.ph).into_bytes();
        for p in &c.px {
            let a = p >> 24;
            let un = |s: u32| if a == 0 { 0 } else { ((p >> s & 255) * 255 / a).min(255) as u8 };
            out.extend([un(16), un(8), un(0), a as u8]);
        }
        std::fs::write(format!("target/{name}{}.pam", if english() { "-en" } else { "" }), out).unwrap();
    }

    /// Aucun texte de Luciole n'est coupé ; `known` : ceux des exemples, trop longs exprès.
    pub fn nothing_cut(known: &[&str]) {
        let cut: Vec<String> = crate::draw::CUT.take().into_iter().filter(|s| !known.iter().any(|k| s.contains(k))).collect();
        assert!(cut.is_empty(), "coupé : {cut:#?}");
    }

    #[test]
    fn apercus_anglais() {
        Lang::English.set();
        apercus();
        apercus_flux();
    }

    #[test]
    pub fn apercus() {
        let t = demo();
        for (card, name) in ["musique", "horloge", "meteo", "agenda", "notifs", "github", "ia", "pomodoro", "taches", "annee", "pc", "batteries"].into_iter().enumerate() {
            let now = agenda::days(2026, 6, 10) * 1440 + 872;
            save(&format!("{name}-une"), &example(card, now, false));
            save(&format!("{name}-deux"), &example(card, now, true));
        }
        save("horloge", &clock(&Moment { year: 2026, hour: 14, minute: 32, weekday: 2, day: 22, month: 12 }, false));
        // Un mois sur six semaines, le dernier jour.
        save("horloge-mois", &clock(&Moment { year: 2026, hour: 23, minute: 59, weekday: 1, day: 31, month: 8 }, true));
        save("musique", &music(&music_base(&t, true), &t, 1));
        let odd = Track { title: "夜に駆ける 🎧 Любовь et un titre interminable".into(), artist: "Ünïcødé & Œuvre — ŁÓDŹ".into(), cover: None, playing: false, duration: 0, volume: Some(0.0), ..t };
        save("musique-extreme", &music(&music_base(&odd, true), &odd, 1));
        save("musique-extreme-une", &music(&music_base(&odd, false), &odd, 1));
        nothing_cut(&["interminable", "Ünïcødé"]);
    }

    #[test]
    pub fn apercus_flux() {
        let at = |d: i64, h: i64, m: i64| (agenda::days(2026, 12, 22) + d) * 1440 + h * 60 + m;
        let ev = |s: i64, e: i64, t: &str, all_day| Event { start: s, end: e, title: t.into(), all_day, home: if t.starts_with('P') { Event::OUTLOOK_WORK } else { Event::GOOGLE } };
        let day = vec![ev(at(0, 0, 0), at(1, 0, 0), "Anniversaire", true), ev(at(0, 9, 30), at(0, 10, 0), "Daily", false), ev(at(0, 11, 0), at(0, 12, 0), "Revue", false), ev(at(0, 15, 0), at(0, 15, 45), "Point produit", false), ev(at(0, 17, 0), at(0, 17, 30), "1:1 avec Léa et un intitulé franchement interminable", false), ev(at(1, 9, 30), at(1, 10, 0), "Daily équipe", false)];
        save("agenda", &agenda(&Agenda::Ready(day.clone(), None), at(0, 14, 32), true));
        save("agenda-soir", &agenda(&Agenda::Ready(day.clone(), None), at(0, 22, 43), true));
        save("agenda-vide", &agenda(&Agenda::Ready(vec![], None), at(0, 7, 0), true));
        save("agenda-refus", &agenda(&Agenda::Ready(day, Some("Outlook")), at(0, 14, 32), true));
        save("agenda-refus-seul", &agenda(&Agenda::Ready(vec![], Some("Outlook")), at(0, 14, 32), true));
        // « Point d'équipe » vient d'Outlook, le reste de Google.
        let mixed = Agenda::Ready(vec![ev(at(0, 15, 0), at(0, 16, 0), "Point", false), ev(at(0, 17, 0), at(0, 18, 0), "Dentiste", false)], None);
        assert_eq!([50, 80, 103, 104, 140].map(|y| agenda_hit(&mixed, at(0, 14, 0), y, true).unwrap()), [Event::OUTLOOK_WORK, Event::OUTLOOK_WORK, Event::OUTLOOK_WORK, Event::GOOGLE, Event::GOOGLE]);
        assert_eq!(agenda_hit(&mixed, at(0, 16, 30), 80, true), Some(Event::GOOGLE));
        assert_eq!(agenda_hit(&mixed, at(0, 19, 0), 80, true), None);
        // Une petite carte ne montre que le prochain.
        assert_eq!(agenda_hit(&mixed, at(0, 14, 0), 140, false), Some(Event::OUTLOOK_WORK));
        save("agenda-lien", &agenda(&Agenda::Missing, at(0, 14, 32), true));
        for (hour, name) in [(3, "nuit"), (9, "matin"), (14, "midi"), (17, "soir"), (23, "fin")] {
            save(&format!("exemple-{name}"), &example(AGENDA, at(0, hour, 52), true));
        }
        let g = |name: &str, text: &str, n: u32| Group { name: name.into(), logo: Logo::of(name), from: None, text: text.into(), ids: (0..n).collect(), open: String::new() };
        save("notifs", &notifications(&[g("Discord", "Théo : tu montes une game ce soir ?", 4), g("Slack", "Léa a posté la maquette v3 dans #produit 🎉 et beaucoup de texte", 12), g("Teams", "Marc : on décale ?", 1)], true));
        save("notifs-autre", &notifications(&[g("PowerToys", "Mise à jour disponible", 1)], true));
        save("github", &example(GITHUB, 0, false));
        apercus_ia();
        for wide in [false, true] {
            save(&format!("agenda-refus-{}", 1 + i32::from(wide)), &agenda(&Agenda::Ready(vec![], Some("Outlook")), at(0, 14, 32), wide));
            save(&format!("agenda-vide-{}", 1 + i32::from(wide)), &agenda(&Agenda::Ready(vec![], None), at(0, 7, 0), wide));
            save(&format!("notifs-vide-{}", 1 + i32::from(wide)), &notifications(&[], wide));
        }
        for (i, (code, night, degrees, next)) in [(0, false, 27, Next::Dry), (0, true, 3, Next::Falls(Sky::Rain, 5)), (2, false, 8, Next::Dry), (3, false, 5, Next::Falls(Sky::Snow, 18)), (61, false, 11, Next::Stops(15)), (71, false, -12, Next::Stops(15)), (95, false, 19, Next::Lasts), (45, false, 0, Next::Falls(Sky::Storm, 20)), (66, false, 1, Next::Stops(20)), (85, true, -1, Next::Lasts), (1, false, 12, Next::Dry), (51, false, 9, Next::Lasts), (80, false, 14, Next::Lasts)].into_iter().enumerate() {
            for wide in [false, true] {
                let hours = (0..18).map(|h| (degrees - (h - 4i32).pow(2) / 12, h < 1 && code > 50 || (5..9).contains(&h))).collect();
                save(&format!("meteo{i}{}", if wide { "-deux" } else { "" }), &weather(Some(&Weather { degrees, night, code, next, from: 14, hours }), true, wide));
            }
        }
        for wide in [false, true] {
            save(&format!("meteo-attente-{}", 1 + i32::from(wide)), &weather(None, true, wide));
            save(&format!("meteo-ville-{}", 1 + i32::from(wide)), &weather(None, false, wide));
            save(&format!("agenda-attente-{}", 1 + i32::from(wide)), &agenda(&Agenda::Waiting, at(0, 14, 32), wide));
            save(&format!("agenda-lien-{}", 1 + i32::from(wide)), &agenda(&Agenda::Missing, at(0, 14, 32), wide));
        }
        nothing_cut(&["interminable", "beaucoup de texte"]);
    }

    /// Toutes les compositions de la carte IA, d'aucune à huit, avec les chiffres les plus longs.
    fn apercus_ia() {
        let at = |d: i64, h: i64, m: i64| (agenda::days(2026, 12, 23) + d) * 1440 + h * 60 + m;
        let now = at(0, 14, 32);
        let limits = |list: &[(Span, u32, i64)]| Ok(Usage { windows: list.iter().map(|(span, used, reset)| Window { span: *span, used: *used, reset: *reset }).collect(), money: None });
        let money = |amount, left, sign| Ok(Usage { windows: Vec::new(), money: Some(Money { amount, left, sign }) });
        let answers = [
            limits(&[(Span::Session, 42, at(0, 17, 40)), (Span::Week, 61, at(6, 9, 0))]),
            limits(&[(Span::Session, 100, at(0, 16, 5)), (Span::Week, 85, at(7, 14, 0))]),
            limits(&[(Span::Month, 10, at(9, 1, 0))]),
            limits(&[(Span::Session, 5, at(0, 18, 0)), (Span::Week, 14, at(3, 20, 40))]),
            money(14.2, false, '$'),
            money(12480.0, false, '$'),
            Ok(Usage { windows: vec![Window { span: Span::Month, used: 26, reset: i64::MAX }], money: Some(Money { amount: 74.5, left: true, sign: '$' }) }),
            money(-110.4, true, '¥'),
        ];
        let state = |answer: &Answer| { let mut s = State::default(); s.receive(answer.clone()); s };
        let states: States = std::array::from_fn(|i| state(&answers[i]));
        let every: Vec<(usize, &State)> = states.iter().enumerate().collect();
        let both = |name: &str, list: &[(usize, &State)]| {
            for wide in [false, true] {
                save(&format!("ia-{name}-{}", 1 + i32::from(wide)), &ai(list, now, wide));
            }
            if !list.is_empty() {
                save(&format!("ia-{name}-detail"), &ai_details(list, now));
            }
        };
        for (i, s) in &every {
            both(&format!("seule{i}"), &[(*i, s)]);
        }
        for n in 0..=8 {
            both(&format!("n{n}"), &every[..n]);
        }
        both("api", &every[4..]);
        both("paire", &[every[0], every[4]]);
        both("trio", &[every[0], every[2], every[6]]);
        let (waiting, silent, refused) = (State::default(), state(&Err(Failure::Silent)), state(&Err(Failure::Refused)));
        let mut late = states[0].clone();
        late.receive(Err(Failure::Silent));
        both("attente", &[(0, &waiting)]);
        both("refus", &[(4, &refused)]);
        both("muettes", &[(0, &late), (1, &silent), (4, &refused), (5, &waiting)]);
        both("muettes-deux", &[(4, &refused), (5, &silent)]);

        // Un clic tombe sur l'IA qu'on voit, et une petite carte garde les plus entamées.
        assert_eq!([(20, 20), (140, 80), (75, 147)].map(|(x, y)| ai_hit(&every[..2], now, x, y, false)), [Some(0), Some(1), Some(1)]);
        assert_eq!([(20, 100), (200, 5)].map(|(x, y)| ai_hit(&every[..2], now, x, y, true)), [Some(0), Some(1)]);
        assert_eq!([(20, 2), (20, 147), (200, 2), (200, 60)].map(|(x, y)| ai_hit(&every, now, x, y, true)), [Some(0), Some(3), Some(4), Some(5)]);
        assert_eq!([(20, 20), (200, 20), (200, 100)].map(|(x, y)| ai_hit(&every[..3], now, x, y, true)), [Some(0), Some(2), None]);
        assert_eq!(fitting(&every, now, false).iter().map(|(i, _)| *i).collect::<Vec<_>>(), [0, 1, 3, 6]);
        assert_eq!(ai_hit(&[], now, 5, 5, false), None);
    }

    #[test]
    fn limites_expirees() {
        let w = |reset| Window { span: Span::Session, used: 42, reset };
        assert_eq!([part(&w(100), 99), part(&w(100), 100), part(&w(i64::MAX), 0)], [42, 0, 42]);
    }

    #[test]
    fn sommes() {
        assert_eq!([0.0, -0.001, 0.42, 14.2, 99.994, 99.996, 412.5, 12480.0, -3.5, -1234.0, 2.5e6].map(amount), ["0,00", "0,00", "0,42", "14,20", "99,99", "100", "413", "12 480", "-3,50", "-1 234", "2 M"]);
        let prices = || [(14.2, '$'), (-3.5, '$'), (12480.0, '¥')].map(|(amount, sign)| price(&Money { amount, left: true, sign }));
        assert_eq!(prices(), ["14,20 $", "-3,50 $", "12 480 ¥"]);
        Lang::English.set();
        assert_eq!([14.2, 12480.0, -1234.0, 2.5e6].map(amount), ["14.20", "12,480", "-1,234", "2M"]);
        assert_eq!(prices(), ["$14.20", "-$3.50", "¥12,480"]);
    }

    #[test]
    fn calcul_des_details() {
        // Semaines à cheval sur deux années.
        assert_eq!([(2026, 12, 23), (2027, 1, 3), (2027, 1, 4), (2024, 12, 30), (2026, 1, 1)].map(|(y, m, d)| week_number(agenda::days(y, m, d), y)), [52, 53, 1, 1, 1]);
        assert_eq!([&[1, 0, 2, 1][..], &[1, 0, 2, 1, 0], &[3, 0, 0], &[], &[1, 1]].map(streak), [2, 2, 0, 0, 2]);
        let now = agenda::days(2026, 12, 23) * 1440 + 600;
        let end = |span, reset| until(&Window { span, used: 1, reset }, now);
        assert_eq!([end(Span::Session, now + 100), end(Span::Week, now + 1440), end(Span::Month, now + 9 * 1440), end(Span::Week, now), end(Span::Session, i64::MAX)], ["jusqu’à 11:40", "jusqu’à jeudi 10:00", "jusqu’au 1er janvier", "", ""]);
        // Les plus longues tiennent sous une barre et dans le détail.
        Lang::English.set();
        assert_eq!([end(Span::Session, now + 100), end(Span::Week, now + 1440), end(Span::Month, now + 9 * 1440)], ["until 11:40", "until Thursday 10:00", "until 1 January"]);
        for text in ["jusqu’à mercredi 17:40", "jusqu’au 28 septembre", "until Wednesday 17:40", "until 28 September"] {
            assert!(measure(text, 11.0, Regular) <= 120.0, "{text} : {}", measure(text, 11.0, Regular));
        }
    }

    #[test]
    fn position_bornee() {
        let mut t = demo();
        t.at = 1000;
        assert_eq!(t.position_at(4000), 105_000);
        assert_eq!(t.position_at(10_000_000), 230_000);
        t.playing = false;
        assert_eq!(t.position_at(4000), 102_000);
        t.duration = 0;
        assert_eq!(t.position_at(4000), 0);
    }

    #[test]
    fn pause_sans_releve() {
        let mut t = Track::default();
        t.update(true, 65_000, 200_000, 1000, 1000);
        t.update(false, 65_000, 200_000, 1000, 4000); // pause : même relevé, l'affichage ne recule pas
        assert_eq!(t.position_at(9000), 68_000);
        t.update(true, 65_000, 200_000, 1000, 10_000); // reprise : le temps de pause n'est pas compté
        assert_eq!(t.position_at(12_000), 70_000);
        t.update(true, 0, 180_000, 12_500, 12_500); // nouveau relevé : il fait foi
        assert_eq!(t.position_at(13_500), 1000);
    }

    #[test]
    fn titres() {
        assert_eq!(wrap("Court", 14.0, Semibold, 112.0), ("Court", ""));
        assert_eq!(wrap("Premier morceau", 14.0, Semibold, 112.0), ("Premier", "morceau"));
        assert_eq!(wrap("Anticonstitutionnellement", 14.0, Semibold, 112.0), ("Anticonstitutionnellement", ""));
    }

    #[test]
    fn zones() {
        assert_eq!(music_hit(205, 119, true), Some(Hit::Toggle));
        assert_eq!(music_hit(286, 13, true), Some(Hit::Volume(1.0)));
        assert_eq!(music_hit(286, 138, true), Some(Hit::Volume(0.0)));
        assert_eq!(music_hit(60, 60, true), None);
        assert_eq!([(73, 35), (99, 35), (125, 35), (30, 35), (99, 90)].map(|(x, y)| music_hit(x, y, false)), [Some(Hit::Previous), Some(Hit::Toggle), Some(Hit::Next), None, None]);
    }
}
