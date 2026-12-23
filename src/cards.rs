//! Contenu de chaque carte, en une ou deux colonnes (`wide`). Aucune dépendance à Windows : ces fonctions se testent hors écran.

use crate::agenda::{self, Event};
use crate::draw::{Canvas, DIM, HOT, INNER, Logo, OFF, ON, Weight::*, measure, wrap};
use crate::usage::Usage;
use crate::{AGENDA, CLOCK, GITHUB, MUSIC, NOTIFICATIONS, WEATHER};

pub const COVER_CELLS: usize = 41 * 41;

/// Une carte vide, d'une ou deux colonnes.
fn card(wide: bool) -> Canvas {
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

/// En large : le jour en toutes lettres et le mois en points, un par jour.
fn month(c: &mut Canvas, m: &Moment) {
    const DAYS: [&str; 7] = ["Dimanche", "Lundi", "Mardi", "Mercredi", "Jeudi", "Vendredi", "Samedi"];
    const MONTHS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    let (year, month, day) = (i64::from(m.year), i64::from(m.month.clamp(1, 12)), i64::from(m.day));
    let first = agenda::days(year, month, 1);
    let next = if month == 12 { agenda::days(year + 1, 1, 1) } else { agenda::days(year, month + 1, 1) };
    c.text(DAYS[m.weekday as usize % 7], 164.0, 29.0, 15.0, Semibold, ON, 0.0, 130.0);
    c.text(&format!("{day} {}", MONTHS[month as usize - 1]), 164.0, 46.0, 12.0, Regular, DIM, 0.0, 130.0);
    for i in 0..next - first {
        let cell = agenda::weekday(first) + i;
        let (r, color) = match (i + 1).cmp(&day) {
            std::cmp::Ordering::Equal => (4.2, HOT),
            std::cmp::Ordering::Less => (3.0, ON),
            std::cmp::Ordering::Greater => (3.0, 0x4a4a51),
        };
        c.disc(168.0 + (cell % 7) as f32 * 12.0, 66.0 + (cell / 7) as f32 * 13.0, if cell % 7 > 4 && i + 1 != day { 1.8 } else { r }, color);
    }
    c.text("sem.", 294.0, 119.0, 11.0, Regular, DIM, 1.0, 40.0);
    c.text(&week_number(first + day - 1, year).to_string(), 294.0, 134.0, 13.0, Semibold, ON, 1.0, 40.0);
}

pub fn clock(m: &Moment, wide: bool) -> Canvas {
    const DAYS: [&str; 7] = ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."];
    const MONTHS: [&str; 12] = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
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
    let date = format!("{} {} {}", DAYS[m.weekday as usize % 7], m.day, MONTHS[(m.month as usize).clamp(1, 12) - 1]);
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

pub struct Weather {
    pub degrees: i32,
    pub night: bool,
    pub sky: Sky,
    pub label: &'static str,
    /// Prochain changement : « pluie à 18 h », « sec dès 15 h »...
    pub next: String,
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
            c.text(&format!("{} h", (w.from + i as i64) % 24), x - 3.0, 134.0, 11.0, Regular, DIM, 0.0, 40.0);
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
        let (title, detail) = if city { ("Météo", "en attente du réseau") } else { ("Choisis ta ville", "clique ici") };
        c.text(title, 18.0, 122.0, 12.0, Regular, ON, 0.0, 112.0);
        c.text(detail, 18.0, 136.0, 11.0, Regular, DIM, 0.0, 116.0);
        return c;
    };
    if wide {
        hours(&mut c, w);
    }
    let wet = matches!(w.sky, Sky::Rain | Sky::Snow | Sky::Storm);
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
            let (v, front) = match w.sky {
                Sky::Clear => (star(x, y, 74.0, 25.0), 0.0),
                Sky::Partly => (star(x, y, 98.0, 21.0), cloud(x, y + 2.0, -12.0, 0.92)),
                Sky::Fog => (if row % 2 == 0 { 0.55 - ((x - 74.0) / 74.0).powi(2) + (col * 7 + row * 5) as f32 % 4.0 * 0.05 } else { 0.0 }, 0.0),
                _ => (0.0, cloud(x, y, 0.0, 1.0)),
            };
            let v = if front > 0.0 { front } else { v };
            let bolt = w.sky == Sky::Storm && matches!((col, row), (10, 3) | (9, 4) | (10, 4) | (8..=9, 5) | (8..=11, 6) | (9..=10, 7) | (9, 8));
            let drop = wet && row >= 7 && (26.0..=122.0).contains(&x);
            if bolt {
                c.disc(x, y, 2.9, ON);
            } else if v > 0.0 {
                let color = if front > 0.0 && matches!(w.sky, Sky::Partly | Sky::Storm) { 0x9a9aa2 } else if v > 0.3 { ON } else { 0x9a9aa2 };
                c.disc(x, y, (1.0 + v * 3.4).min(2.7), color);
            } else if drop && w.sky == Sky::Snow && (col + row) % 2 == 0 {
                c.disc(x, y, 1.5, ON);
            } else if drop && w.sky != Sky::Snow && (col + row) % 3 == 0 {
                c.disc(x, y, 1.9, 0x9a9aa2);
            } else {
                c.disc(x, y, 0.7, OFF);
            }
        }
    }
    c.digits(&format!("{}°", w.degrees), 18, 71, 5, 4, ON);
    c.text(w.label, 18.0, 122.0, 12.0, Regular, ON, 0.0, 112.0);
    c.text(&w.next, 18.0, 136.0, 11.0, Regular, DIM, 0.0, 112.0);
    c
}

fn header(c: &mut Canvas, title: &str, detail: &str) {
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
fn message(c: &mut Canvas, title: &str, detail: &str) {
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

fn clock_text(t: i64) -> String {
    format!("{}:{:02}", t.rem_euclid(1440) / 60, t % 60)
}

fn delay(minutes: i64) -> String {
    match minutes {
        ..60 => format!("dans {} min", minutes.max(1)),
        _ => format!("dans {} h {:02}", minutes / 60, minutes % 60),
    }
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
    const DAYS: [&str; 7] = ["Lundi", "Mardi", "Mercredi", "Jeudi", "Vendredi", "Samedi", "Dimanche"];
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
        Agenda::Missing => Some(("Aucun agenda relié", "à relier dans les paramètres")),
        Agenda::Waiting => Some(("Agenda", "en attente du réseau")),
        Agenda::Ready(..) => None,
    };
    if let Some((title, detail)) = missing {
        header(&mut c, "Agenda", "");
        message(&mut c, title, detail);
        return c;
    }

    let next = upcoming(events, now);
    let detail = match timed.iter().find(|e| e.end > now || e.start >= now) {
        _ if refused.is_some() => format!("{} à relier", refused.unwrap_or_default()),
        Some(e) if e.start <= now => "en cours".into(),
        Some(e) => delay(e.start - now),
        None if timed.is_empty() => "rien aujourd’hui".into(),
        None => "journée finie".to_owned(),
    };
    header(&mut c, "Agenda", if wide { &detail } else { "" });
    if next.is_empty() {
        let (title, detail) = if refused.is_some() { ("Agenda illisible", "Clique ici pour le relier de nouveau") } else { ("Rien de prévu", "sur les sept prochains jours") };
        message(&mut c, title, detail);
    }
    if !wide {
        // Un seul rendez-vous, avec la place de le lire.
        if let Some(e) = next.first() {
            let day = e.start.div_euclid(1440).max(today);
            let (first, second) = wrap(&e.title, 13.0, Semibold, 116.0);
            let near = refused.is_some() || day == today && !e.all_day;
            let when = if near { detail } else { ["Aujourd’hui", "Demain", DAYS[agenda::weekday(day) as usize]][(day - today).min(2) as usize].into() };
            c.text(&when, 16.0, 81.0, 11.0, Regular, if refused.is_some() { HOT } else { DIM }, 0.0, 116.0);
            c.text(first, 16.0, 98.0, 13.0, Semibold, ON, 0.0, 116.0);
            c.text(second, 16.0, 114.0, 13.0, Semibold, ON, 0.0, 116.0);
            let hours = if e.all_day { "Toute la journée".into() } else { format!("{} à {}", clock_text(e.start), clock_text(e.end)) };
            c.text(&hours, 16.0, if second.is_empty() { 114.0 } else { 131.0 }, 11.0, Regular, DIM, 0.0, 116.0);
        }
        return c;
    }
    for (i, e) in next.iter().take(2).enumerate() {
        let top = 70.0 + i as f32 * 34.0;
        let day = e.start.div_euclid(1440).max(today);
        let title = match day - today {
            0 => e.title.clone(),
            1 => format!("Demain, {}", e.title),
            _ => format!("{}, {}", DAYS[agenda::weekday(day) as usize], e.title),
        };
        let (when, label) = if e.all_day { ("Toute la journée".into(), "Jour".into()) } else { (format!("{} à {}", clock_text(e.start), clock_text(e.end)), clock_text(e.start)) };
        let w = tag(&mut c, top + 5.0, &label, day == today && !e.all_day);
        two_lines(&mut c, 16.0, top, 268.0 - w, &title, &when);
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
    header(&mut c, "Notifications", &if wide { format!("{total} en attente") } else { String::new() });
    if groups.is_empty() {
        message(&mut c, "Rien de nouveau", "Les prochaines arriveront ici");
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
    c.text(if wide { "contributions aujourd’hui" } else { "contributions" }, 18.0, 133.0, 12.0, Regular, DIM, 0.0, if wide { 170.0 } else { 112.0 });
    if let Some(days) = g.filter(|_| wide).map(|g| streak(&g.levels)).filter(|d| *d > 1) {
        c.text(&format!("{days} jours"), 292.0, 115.0, 15.0, Semibold, ON, 1.0, 90.0);
        c.text("d’affilée", 292.0, 133.0, 12.0, Regular, DIM, 1.0, 90.0);
    }
    c
}

/// Pourcentages affichés à l'instant `now` (minutes locales) : une fenêtre expirée repart de zéro.
pub fn usage_now(u: &Usage, now: i64) -> (Option<u32>, Option<u32>) {
    let at = |w: Option<(u32, i64)>| w.map(|(p, reset)| if now >= reset { 0 } else { p.min(100) });
    (at(u.session), at(u.week))
}

/// En large : la même chose en deux lignes, avec l'heure où chaque compteur repart de zéro.
fn limits(c: &mut Canvas, parts: [(&str, Option<u32>, String); 2]) {
    for (i, (name, part, until)) in parts.into_iter().enumerate() {
        let top = 14.0 + i as f32 * 62.0;
        let color = if part.is_some_and(|p| p >= 80) { HOT } else { ON };
        c.text(name, 166.0, top + 13.0, 13.0, Semibold, ON, 0.0, 80.0);
        c.text(&part.map_or("--".into(), |p| format!("{p} %")), 294.0, top + 13.0, 13.0, Semibold, color, 1.0, 60.0);
        for dot in 0..18 {
            let lit = part.is_some_and(|p| dot * 100 < p * 18);
            c.disc(168.5 + dot as f32 * 7.24, top + 27.0, 2.3, if lit { color } else { OFF });
        }
        c.text(&until, 166.0, top + 46.0, 11.0, Regular, DIM, 0.0, 128.0);
    }
}

/// « jusqu'à 17:40 », ou « jusqu'à lundi 9:00 » pour la semaine. Rien si la fenêtre n'a pas commencé ou vient de finir.
fn until(window: Option<(u32, i64)>, now: i64, long: bool) -> String {
    const DAYS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
    match window {
        Some((_, reset)) if reset > now && reset < i64::MAX => {
            let day = if long { format!("{} ", DAYS[agenda::weekday(reset.div_euclid(1440)) as usize]) } else { String::new() };
            format!("jusqu’à {day}{}", clock_text(reset))
        }
        _ => String::new(),
    }
}

/// `now` : minute locale.
pub fn claude(usage: &Usage, now: i64, wide: bool) -> Canvas {
    let (session, week) = usage_now(usage, now);
    let mut c = card(wide);
    if wide {
        limits(&mut c, [("Session", session, until(usage.session, now, false)), ("Semaine", week, until(usage.week, now, true))]);
    }
    let mut ring = |n: u32, radius: f32, r: f32, part: Option<u32>, color: u32| {
        let part = part.unwrap_or(0);
        for i in 0..n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let lit = (i * 100) < part * n;
            c.disc(74.0 + radius * a.cos(), 74.0 + radius * a.sin(), r, if !lit { OFF } else if part >= 80 { HOT } else { color });
        }
    };
    ring(48, 61.0, 2.2, session, ON);
    ring(40, 51.0, 1.7, week, DIM);
    let (text, width) = match session {
        Some(p) => (p.to_string(), p.to_string().len() as i32 * 24 - 4),
        None => ("--".into(), 28),
    };
    c.digits(&text, 74 - width / 2 - if session.is_some() { 5 } else { 0 }, 56, 4, 3, if session.is_some() { ON } else { OFF });
    if session.is_some() {
        c.text("%", (74 + width / 2) as f32 - 1.0, 83.0, 12.0, Regular, DIM, 0.0, 20.0);
    }
    c.text("Claude", 74.0, 102.0, 12.0, Regular, DIM, 0.5, 80.0);
    c
}

/// Morceau d'exemple ; sa pochette est un simple dégradé, du rose au bleu.
fn demo() -> Track {
    let cover = (0..COVER_CELLS as u32).map(|i| (255 - i / 41 * 5) << 16 | (90 + i % 41 * 3) << 8 | (150 + i / 41 * 2)).collect();
    Track { title: "Nuit de marbre".into(), artist: "Les Cariatides".into(), cover: Some(cover), playing: true, position: 102_000, at: 1, stamp: 1, duration: 230_000, volume: Some(0.7) }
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
            weather(Some(&Weather { degrees: 8, night: false, sky: Sky::Partly, label: "Éclaircies", next: "pas de pluie prévue".into(), from: 14, hours }), true, wide)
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
            agenda(&Agenda::Ready(vec![event(-150, 30, "Appel"), event(0, 45, "Point d’équipe"), event(120, 30, "Café avec Léa")], None), now, wide)
        }
        NOTIFICATIONS => {
            let group = |name: &str, logo, text: &str, n: u32| Group { name: name.into(), logo: Logo::Known(logo), from: None, text: text.into(), ids: (0..n).collect(), open: String::new() };
            notifications(&[group("Discord", 0, "Théo : tu montes une game ce soir ?", 4), group("Slack", 1, "Léa a posté la maquette dans #produit", 12), group("Teams", 2, "Marc : on décale ?", 1)], wide)
        }
        GITHUB => {
            let mut n = 7u32;
            let mut level = || {
                n = n.wrapping_mul(1103515245).wrapping_add(12345);
                (n >> 16) as u8 % 5
            };
            github(Some(&GitHub { levels: (0..WEEKS * 7 - 4).map(|_| level()).collect(), today: 31, login: String::new() }), wide)
        }
        _ => claude(&Usage { session: Some((42, now + 95)), week: Some((61, now + 4 * 1440)) }, now, wide),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn save(name: &str, c: &Canvas) {
        let mut out = format!("P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n", c.pw, c.ph).into_bytes();
        for p in &c.px {
            let a = p >> 24;
            let un = |s: u32| if a == 0 { 0 } else { ((p >> s & 255) * 255 / a).min(255) as u8 };
            out.extend([un(16), un(8), un(0), a as u8]);
        }
        std::fs::write(format!("target/{name}.pam"), out).unwrap();
    }

    #[test]
    pub fn apercus() {
        let t = demo();
        for (card, name) in ["musique", "horloge", "meteo", "agenda", "notifs", "github", "claude"].into_iter().enumerate() {
            save(&format!("{name}-une"), &example(card, 872, false));
            save(&format!("{name}-deux"), &example(card, 872, true));
        }
        save("horloge", &clock(&Moment { year: 2026, hour: 14, minute: 32, weekday: 2, day: 22, month: 12 }, false));
        // Un mois sur six semaines, le dernier jour.
        save("horloge-mois", &clock(&Moment { year: 2026, hour: 23, minute: 59, weekday: 1, day: 31, month: 8 }, true));
        save("musique", &music(&music_base(&t, true), &t, 1));
        let odd = Track { title: "夜に駆ける 🎧 Любовь et un titre interminable".into(), artist: "Ünïcødé & Œuvre — ŁÓDŹ".into(), cover: None, playing: false, duration: 0, volume: Some(0.0), ..t };
        save("musique-extreme", &music(&music_base(&odd, true), &odd, 1));
        save("musique-extreme-une", &music(&music_base(&odd, false), &odd, 1));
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
        let used = |session, week| Usage { session: Some((session, at(0, 17, 40))), week: Some((week, at(6, 9, 0))) };
        save("claude", &claude(&used(42, 61), at(0, 14, 32), false));
        save("claude-plein", &claude(&used(100, 85), at(0, 14, 32), false));
        save("claude-rien", &claude(&Usage::default(), 0, false));
        save("claude-rien-deux", &claude(&Usage::default(), 0, true));
        save("claude-plein-deux", &claude(&used(100, 85), at(0, 14, 32), true));
        for wide in [false, true] {
            save(&format!("agenda-refus-{}", 1 + i32::from(wide)), &agenda(&Agenda::Ready(vec![], Some("Outlook")), at(0, 14, 32), wide));
            save(&format!("agenda-vide-{}", 1 + i32::from(wide)), &agenda(&Agenda::Ready(vec![], None), at(0, 7, 0), wide));
            save(&format!("notifs-vide-{}", 1 + i32::from(wide)), &notifications(&[], wide));
        }
        for (i, (sky, night, degrees, label, next)) in [(Sky::Clear, false, 27, "Grand soleil", "pas de pluie prévue"), (Sky::Clear, true, 3, "Ciel clair", "pluie à 5 h"), (Sky::Partly, false, 8, "Éclaircies", "pas de pluie prévue"), (Sky::Cloud, false, 5, "Couvert", "pluie à 18 h"), (Sky::Rain, false, 11, "Pluie", "sec dès 15 h"), (Sky::Snow, false, -12, "Neige", "sec dès 15 h"), (Sky::Storm, false, 19, "Orage", "sec dès 20 h"), (Sky::Fog, false, 0, "Brouillard", "pas de pluie prévue")].into_iter().enumerate() {
            save(&format!("meteo{i}"), &weather(Some(&Weather { degrees, night, sky, label, next: next.into(), from: 14, hours: (0..18).map(|h| (degrees - (h - 4i32).pow(2) / 12, (5..9).contains(&h))).collect() }), true, false));
            if i == 4 {
                save("meteo4-deux", &weather(Some(&Weather { degrees, night, sky, label, next: next.into(), from: 14, hours: (0..18).map(|h| (degrees - (h - 4i32).pow(2) / 12, h < 1 || (5..9).contains(&h))).collect() }), true, true));
            }
        }
        save("meteo8", &weather(None, true, false));
    }

    #[test]
    fn usage_expire() {
        let u = Usage { session: Some((42, 100)), week: Some((61, 500)) };
        assert_eq!(usage_now(&u, 99), (Some(42), Some(61)));
        assert_eq!(usage_now(&u, 100), (Some(0), Some(61)));
        assert_eq!(usage_now(&Usage::default(), 0), (None, None));
    }

    #[test]
    fn calcul_des_details() {
        // Semaines à cheval sur deux années.
        assert_eq!([(2026, 12, 23), (2027, 1, 3), (2027, 1, 4), (2024, 12, 30), (2026, 1, 1)].map(|(y, m, d)| week_number(agenda::days(y, m, d), y)), [52, 53, 1, 1, 1]);
        assert_eq!([&[1, 0, 2, 1][..], &[1, 0, 2, 1, 0], &[3, 0, 0], &[], &[1, 1]].map(streak), [2, 2, 0, 0, 2]);
        let now = agenda::days(2026, 12, 23) * 1440 + 600;
        assert_eq!([until(Some((1, now + 100)), now, false), until(Some((1, now + 1440)), now, true), until(Some((1, now)), now, true), until(Some((1, i64::MAX)), now, false)], ["jusqu’à 11:40", "jusqu’à jeudi 10:00", "", ""]);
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
