//! Fenêtre des paramètres : ce qu'elle montre et ses zones cliquables. Comme les cartes, elle se dessine et se teste hors écran.

use crate::cards::Agenda;
use crate::draw::{Canvas, DIM, HOT, OFF, ON, Weight::*, measure};
use crate::settings::{APPS, City, NAMES, Settings};
use crate::{AGENDA, CLAUDE, CLOCK, COUNT, GITHUB, MUSIC, NOTIFICATIONS, WEATHER};

pub const WIDTH: i32 = 600;
pub const HEIGHT: i32 = 488;
/// Dernière page, après celles des cartes.
pub const GENERAL: usize = COUNT;
pub const SERVICES: [&str; 2] = ["Google", "Outlook"];

const LEFT: f32 = 200.0;
const RIGHT: f32 = 576.0;
const WIDE: f32 = RIGHT - LEFT;
const ROWS: f32 = 240.0;
const ROW: f32 = 44.0;
const RAISED: u32 = 0x1d1d20;
const HOVER: u32 = 0x2b2b30;
const INK: u32 = 0x0a0a0b;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Close,
    Page(usize),
    /// Montre ou cache une carte.
    Show(usize),
    /// Affiche ou tait les notifications d'une application.
    App(usize),
    Field,
    Apply,
    City(usize),
    Paste(usize),
    Where(usize),
    Remove(usize),
    /// Ouvre la page de Windows qui autorise la lecture des notifications.
    Access,
    Startup,
}

pub struct Zone {
    pub action: Action,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

pub fn hit(zones: &[Zone], x: i32, y: i32) -> Option<Action> {
    let (x, y) = (x as f32, y as f32);
    zones.iter().find(|z| x >= z.x && x < z.x + z.w && y >= z.y && y < z.y + z.h).map(|z| z.action)
}

/// Zone suivante au clavier. La liste des pages ne compte que pour un arrêt, les flèches font le reste.
pub fn next(zones: &[Zone], page: usize, from: Option<Action>, back: bool) -> Option<Action> {
    let stops: Vec<Action> = zones.iter().map(|z| z.action).filter(|a| !matches!(a, Action::Page(n) if *n != page)).collect();
    let at = stops.iter().position(|a| Some(*a) == from);
    let next = match (at, back) {
        (None, false) => 0,
        (None, true) => stops.len() - 1,
        (Some(i), false) => (i + 1) % stops.len(),
        (Some(i), true) => (i + stops.len() - 1) % stops.len(),
    };
    stops.get(next).copied()
}

/// Champ de texte d'une ligne. `caret` est une position en octets.
#[derive(Default, Debug, PartialEq)]
pub struct Field {
    pub text: String,
    pub caret: usize,
    /// Tout est sélectionné : la prochaine frappe remplace.
    pub all: bool,
}

#[derive(Clone, Copy)]
pub enum Move {
    Left,
    Right,
    Home,
    End,
}

impl Field {
    pub fn set(&mut self, text: &str) {
        *self = Self { text: text.into(), caret: text.len(), all: false };
    }

    pub fn insert(&mut self, s: &str) {
        self.clear_selection();
        for c in s.trim_matches(['\r', '\n']).chars().filter(|c| !c.is_control()) {
            if self.text.chars().count() < 60 {
                self.text.insert(self.caret, c);
                self.caret += c.len_utf8();
            }
        }
    }

    pub fn erase(&mut self, forward: bool) {
        if self.clear_selection() {
            return;
        }
        let from = self.caret;
        self.go(if forward { Move::Right } else { Move::Left });
        let (a, b) = (from.min(self.caret), from.max(self.caret));
        self.text.replace_range(a..b, "");
        self.caret = a;
    }

    pub fn go(&mut self, to: Move) {
        self.caret = match to {
            Move::Home => 0,
            Move::End => self.text.len(),
            Move::Left if self.all => 0,
            Move::Right if self.all => self.text.len(),
            Move::Left => self.text[..self.caret].char_indices().next_back().map_or(0, |(i, _)| i),
            Move::Right => self.text[self.caret..].chars().next().map_or(self.caret, |c| self.caret + c.len_utf8()),
        };
        self.all = false;
    }

    fn clear_selection(&mut self) -> bool {
        let all = std::mem::take(&mut self.all);
        if all {
            self.set("");
        }
        all
    }
}

#[derive(Default)]
pub enum Search {
    #[default]
    Idle,
    Waiting,
    Found(Vec<City>),
    Failed,
}

#[derive(Default)]
pub struct Panel {
    pub page: usize,
    pub hover: Option<Action>,
    pub focus: Option<Action>,
    /// Le contour de sélection n'apparaît qu'au clavier.
    pub keys: bool,
    pub field: Field,
    pub search: Search,
    /// Lien d'agenda dont le retrait attend un second clic.
    pub confirm: Option<usize>,
    /// Réponse à la dernière action ; `true` si c'est un problème.
    pub note: Option<(bool, String)>,
    pub startup: bool,
}

impl Panel {
    pub fn enter(&mut self, page: usize, settings: &Settings) {
        *self = Self { page, hover: self.hover, focus: self.focus, keys: self.keys, startup: self.startup, ..Default::default() };
        match page {
            WEATHER => self.field.set(&settings.city.name),
            GITHUB => self.field.set(&settings.github),
            _ => {}
        }
    }
}

/// Ce que la fenêtre a besoin de savoir de l'application.
pub struct Facts<'a> {
    pub settings: &'a Settings,
    /// La carte de la page ouverte, telle qu'elle est sur le bureau.
    pub card: Option<Canvas>,
    pub agenda: &'a Agenda,
    /// Services dont un lien est enregistré, dans l'ordre de `SERVICES`.
    pub linked: [bool; 2],
    pub login: Option<&'a str>,
    /// Cartes dont le dernier relevé n'a pas abouti.
    pub failed: [bool; COUNT],
}

impl Facts<'_> {
    fn refused(&self, service: usize) -> bool {
        matches!(self.agenda, Agenda::Ready(_, Some(s)) if *s == SERVICES[service])
    }

    /// Une carte affichée qui demande de l'aide.
    fn trouble(&self, card: usize) -> bool {
        !self.settings.hidden[card] && (self.failed[card] || card == AGENDA && (0..2).any(|s| self.refused(s)))
    }
}

struct Sheet<'a> {
    c: Canvas,
    zones: Vec<Zone>,
    panel: &'a Panel,
}

impl Sheet<'_> {
    fn zone(&mut self, action: Action, x: f32, y: f32, w: f32, h: f32) {
        self.zones.push(Zone { action, x, y, w, h });
        if self.panel.keys && self.panel.focus == Some(action) && action != Action::Field {
            self.c.outline(x + 1.0, y + 1.0, w - 2.0, h - 2.0, 8.0, ON);
        }
    }

    fn hot(&self, action: Action) -> bool {
        self.panel.hover == Some(action)
    }

    /// Titre d'une ligne de réglage, avec une explication en dessous s'il y en a une.
    fn label(&mut self, x: f32, y: f32, max: f32, title: &str, detail: &str, color: u32) {
        self.c.text(title, x, y + if detail.is_empty() { 26.5 } else { 19.5 }, 13.0, Regular, ON, 0.0, max);
        self.c.text(detail, x, y + 34.0, 11.0, Regular, color, 0.0, max);
    }

    /// Ligne à interrupteur ; toute la ligne se clique. L'interrupteur est une matrice de points dont le bloc allumé change de côté.
    fn switch(&mut self, y: f32, logo: Option<Option<usize>>, title: &str, detail: &str, on: bool, action: Action) {
        if let Some(logo) = logo {
            self.c.logo(logo, LEFT as i32, y as i32 + 14);
        }
        let x = LEFT + if logo.is_some() { 26.0 } else { 0.0 };
        self.label(x, y, RIGHT - 56.0 - x, title, detail, DIM);
        let (left, top) = (RIGHT - 44.0, y + 11.0);
        self.c.pill(left, top, 44.0, 22.0, 7.0, if self.hot(action) { HOVER } else { RAISED });
        for i in 0..21 {
            let (col, row) = (i % 7, i / 7);
            let (r, color) = match if on { col >= 4 } else { col <= 2 } {
                true if on => (2.1, ON),
                true => (1.7, 0x77777f),
                false => (0.8, 0x4a4a51),
            };
            self.c.disc(left + 7.0 + col as f32 * 5.0, top + 6.0 + row as f32 * 5.0, r, color);
        }
        self.zone(action, LEFT - 8.0, y, WIDE + 16.0, ROW);
    }

    /// Bouton calé à droite sur `right` ; renvoie son bord gauche.
    fn button(&mut self, right: f32, y: f32, title: &str, strong: bool, action: Action) -> f32 {
        let w = (measure(title, 12.0, Semibold) + 24.0).ceil();
        let hot = self.hot(action);
        let (back, ink) = if strong { (if hot { 0xd0d0d6 } else { ON }, INK) } else { (if hot { HOVER } else { RAISED }, ON) };
        self.c.pill(right - w, y, w, 28.0, 8.0, back);
        self.c.text(title, right - w / 2.0, y + 18.5, 12.0, Semibold, ink, 0.5, w);
        self.zone(action, right - w - 2.0, y - 2.0, w + 4.0, 32.0);
        right - w
    }

    fn field(&mut self, y: f32, w: f32, hint: &str) {
        let f = &self.panel.field;
        let active = self.panel.focus == Some(Action::Field);
        self.c.pill(LEFT, y, w, 36.0, 8.0, if active { DIM } else if self.hot(Action::Field) { 0x4a4a51 } else { OFF });
        self.c.pill(LEFT + 1.0, y + 1.0, w - 2.0, 34.0, 7.0, 0x101012);
        let (x, base) = (LEFT + 12.0, y + 22.5);
        if active && f.all && !f.text.is_empty() {
            let end = measure(&f.text, 13.0, Regular).min(w - 24.0);
            self.c.rect(x - 2.0, y + 9.0, end + 4.0, 18.0, 0x3a3a40);
        }
        if f.text.is_empty() {
            self.c.text(hint, x, base, 13.0, Regular, 0x77777f, 0.0, w - 24.0);
        }
        self.c.text(&f.text, x, base, 13.0, Regular, ON, 0.0, w - 24.0);
        if active && !f.all {
            let at = measure(&f.text[..f.caret], 13.0, Regular).min(w - 24.0);
            self.c.rect((x + at).round(), y + 9.0, 2.0, 18.0, HOT);
        }
        self.zone(Action::Field, LEFT, y, w, 36.0);
    }

    fn notes(&mut self, y: f32, lines: &[(&str, bool)]) {
        for (i, (line, trouble)) in lines.iter().enumerate() {
            self.c.text(line, LEFT, y + i as f32 * 17.0, 11.5, Regular, if *trouble { HOT } else { DIM }, 0.0, WIDE);
        }
    }

    fn rule(&mut self, y: f32) {
        self.c.rect(LEFT, y, WIDE, 1.0, RAISED);
    }
}

/// Neuf points, dont un allumé : l'icône de Luciole.
fn mark(c: &mut Canvas, x: f32, y: f32, step: f32, r: f32) {
    for i in 0..9 {
        let color = if i == 5 { HOT } else if matches!(i, 0 | 1 | 3 | 4) { ON } else { DIM };
        c.disc(x + (i % 3) as f32 * step, y + (i / 3) as f32 * step, if i == 5 { r * 1.3 } else { r }, color);
    }
}

pub fn view(panel: &Panel, facts: &Facts) -> (Canvas, Vec<Zone>) {
    let mut s = Sheet { c: Canvas::card(WIDTH, HEIGHT), zones: Vec::new(), panel };
    rail(&mut s, facts);
    stage(&mut s, facts);
    let page = panel.page;
    let title = NAMES.get(page).copied().unwrap_or("Général");
    s.c.text(title, LEFT, 37.0, 16.0, Semibold, ON, 0.0, 300.0);

    if page < COUNT {
        let detail = match page {
            MUSIC => "Se cache quand rien ne joue, 5 min après une pause",
            NOTIFICATIONS => "Se cache quand il n’y a rien de nouveau",
            _ => "",
        };
        s.switch(ROWS, None, "Afficher sur le bureau", detail, !facts.settings.hidden[page], Action::Show(page));
        s.rule(ROWS + ROW);
    }
    let below = ROWS + ROW;
    match page {
        CLOCK => s.notes(below + 28.0, &[("Un point par minute. Le point orange est la minute en cours.", false)]),
        MUSIC => s.notes(below + 28.0, &[("Suit Spotify : titre, pochette, lecture et volume.", false)]),
        WEATHER => weather(&mut s, facts),
        AGENDA => agenda(&mut s, facts),
        NOTIFICATIONS => {
            if facts.failed[NOTIFICATIONS] {
                s.label(LEFT, below, 220.0, "Lecture bloquée", "Windows refuse l’accès aux notifications", HOT);
                s.button(RIGHT, below + 8.0, "Autoriser", true, Action::Access);
            } else {
                for (i, name) in APPS.iter().enumerate() {
                    let y = below + i as f32 * ROW;
                    s.switch(y, Some((i < 3).then_some(i)), name, "", !facts.settings.muted[i], Action::App(i));
                }
            }
        }
        GITHUB => github(&mut s, facts),
        CLAUDE => {
            s.notes(below + 28.0, &[("Grand anneau : session de 5 heures. Petit anneau : semaine.", false), ("Un anneau devient orange à partir de 80 %.", false)]);
            if facts.failed[CLAUDE] {
                s.notes(below + 74.0, &[("Claude Code ne répond pas. Vérifie qu’il est installé et connecté.", true)]);
            }
        }
        _ => {
            s.switch(ROWS, None, "Lancer avec Windows", "", panel.startup, Action::Startup);
            s.rule(ROWS + ROW);
            s.notes(below + 28.0, &[("Tes paramètres et tes liens d’agenda restent sur ce PC.", false)]);
        }
    }

    let color = if s.hot(Action::Close) { ON } else { DIM };
    for i in 0..5 {
        let d = i as f32 * 3.0;
        s.c.disc(566.0 + d, 26.0 + d, 1.3, color);
        s.c.disc(578.0 - d, 26.0 + d, 1.3, color);
    }
    s.zone(Action::Close, 556.0, 16.0, 32.0, 32.0);
    (s.c, s.zones)
}

/// Colonne de gauche : une ligne par carte. Le point dit si elle est affichée, ou en orange si elle a besoin d'aide.
fn rail(s: &mut Sheet, facts: &Facts) {
    mark(&mut s.c, 25.0, 26.0, 5.0, 1.7);
    s.c.text("Luciole", 46.0, 36.0, 14.0, Semibold, ON, 0.0, 110.0);
    for i in 0..(HEIGHT - 48) / 6 {
        s.c.disc(178.0, 27.0 + i as f32 * 6.0, 0.7, 0x3a3a40);
    }
    for page in 0..=GENERAL {
        let action = Action::Page(page);
        let y = if page == GENERAL { HEIGHT as f32 - 48.0 } else { 60.0 + page as f32 * 34.0 };
        let (open, hot) = (s.panel.page == page, s.hot(action));
        if open || hot {
            s.c.pill(12.0, y, 154.0, 32.0, 8.0, if open { RAISED } else { 0x131315 });
        }
        if page < COUNT {
            let (r, color) = match facts.settings.hidden[page] {
                _ if facts.trouble(page) => (2.6, HOT),
                false => (2.6, ON),
                true => (1.8, 0x4a4a51),
            };
            s.c.disc(29.0, y + 16.0, r, color);
        }
        s.c.text(NAMES.get(page).unwrap_or(&"Général"), if page < COUNT { 44.0 } else { 25.0 }, y + 20.5, 13.0, Regular, if open || hot { ON } else { DIM }, 0.0, 116.0);
        s.zone(action, 12.0, y, 154.0, 32.0);
    }
}

/// Aperçu : la vraie carte sur un bout de bureau, estompée si elle est cachée.
fn stage(s: &mut Sheet, facts: &Facts) {
    s.c.pill(LEFT, 56.0, WIDE, 172.0, 10.0, 0x141416);
    for i in 0..46 * 20 {
        s.c.disc(208.0 + (i % 46) as f32 * 8.0, 66.0 + (i / 46) as f32 * 8.0, 0.8, 0x2b2b30);
    }
    match &facts.card {
        Some(card) => s.c.paste(card, LEFT as i32 + (WIDE as i32 - card.w) / 2, 68, if facts.settings.hidden[s.panel.page] { 0.3 } else { 1.0 }),
        None => mark(&mut s.c, 354.0, 108.0, 34.0, 11.0),
    }
}

fn weather(s: &mut Sheet, facts: &Facts) {
    s.c.text("Ville", LEFT, 305.0, 12.0, Regular, DIM, 0.0, 200.0);
    s.field(314.0, WIDE, "Cherche une ville");
    let city = &facts.settings.city;
    match &s.panel.search {
        Search::Idle if facts.trouble(WEATHER) => s.notes(372.0, &[("Pas de réponse d’Open-Meteo. Nouvel essai automatique.", true)]),
        Search::Idle => s.notes(372.0, &[(&city.region, false), ("Prévisions d’Open-Meteo, relues toutes les 30 minutes.", false)]),
        Search::Waiting => s.notes(372.0, &[("Recherche…", false)]),
        Search::Failed => s.notes(372.0, &[("Pas de réponse. Vérifie ta connexion à Internet.", true)]),
        Search::Found(list) if list.is_empty() => s.notes(372.0, &[("Aucune ville trouvée. Écris au moins trois lettres.", false)]),
        Search::Found(list) => {
            for (i, city) in list.iter().enumerate() {
                let (action, y) = (Action::City(i), 354.0 + i as f32 * 30.0);
                if s.hot(action) || s.panel.focus == Some(action) {
                    s.c.pill(LEFT, y, WIDE, 30.0, 8.0, RAISED);
                }
                let w = measure(&city.name, 13.0, Regular).min(200.0);
                s.c.text(&city.name, LEFT + 12.0, y + 19.5, 13.0, Regular, ON, 0.0, 200.0);
                s.c.text(&city.region, LEFT + 20.0 + w, y + 19.5, 12.0, Regular, DIM, 0.0, WIDE - 32.0 - w);
                s.zone(action, LEFT, y, WIDE, 30.0);
            }
        }
    }
}

fn agenda(s: &mut Sheet, facts: &Facts) {
    for (i, service) in SERVICES.iter().enumerate() {
        let y = ROWS + ROW + i as f32 * 48.0 + 2.0;
        let (linked, refused) = (facts.linked[i], facts.refused(i));
        let state = match () {
            _ if refused => "Lien refusé",
            _ if linked => "Relié",
            _ => "Pas relié",
        };
        s.label(LEFT, y, 120.0, service, state, if refused { HOT } else { DIM });
        let left = s.button(RIGHT, y + 8.0, if linked && !refused { "Remplacer" } else { "Coller le lien" }, !linked || refused, Action::Paste(i));
        if linked {
            let sure = s.panel.confirm == Some(i);
            s.button(left - 8.0, y + 8.0, if sure { "Confirmer le retrait" } else { "Retirer" }, false, Action::Remove(i));
        } else {
            s.button(left - 8.0, y + 8.0, "Où le trouver ?", false, Action::Where(i));
        }
        s.rule(y + 47.0);
    }
    match &s.panel.note {
        Some((trouble, text)) => {
            let (first, second) = crate::draw::wrap(text, 11.5, Regular, WIDE);
            s.notes(410.0, &[(first, *trouble), (second, *trouble)]);
        }
        None if facts.linked == [true; 2] && !(0..2).any(|i| facts.refused(i)) => s.notes(410.0, &[("Agendas relus toutes les 15 minutes.", false), ("Un rendez-vous présent dans les deux n’apparaît qu’une fois.", false)]),
        None => s.notes(410.0, &[("Copie le lien iCal de ton agenda, puis clique sur « Coller le lien ».", false), ("Un rendez-vous présent dans les deux agendas n’apparaît qu’une fois.", false)]),
    }
}

fn github(s: &mut Sheet, facts: &Facts) {
    s.c.text("Compte suivi", LEFT, 305.0, 12.0, Regular, DIM, 0.0, 200.0);
    let changed = s.panel.field.text.trim() != facts.settings.github;
    let mut w = WIDE;
    if changed {
        w = s.button(RIGHT, 318.0, "Valider", true, Action::Apply) - 8.0 - LEFT;
    }
    s.field(314.0, w, "Ton compte connecté");
    let known = facts.login.map(|l| format!("Contributions de {l}."));
    match &s.panel.note {
        Some((trouble, text)) => s.notes(372.0, &[(text, *trouble)]),
        None if facts.trouble(GITHUB) => s.notes(372.0, &[("GitHub ne répond pas pour ce compte.", true), ("Vérifie le nom, ou connecte l’outil gh avec « gh auth login ».", false)]),
        None => s.notes(372.0, &[(known.as_deref().unwrap_or("En attente de GitHub…"), false), ("Laisse vide pour suivre le compte connecté à l’outil gh.", false)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards;

    fn city(name: &str, region: &str) -> City {
        City { name: name.into(), region: region.into(), latitude: 0.0, longitude: 0.0 }
    }

    /// Chaque page, dans ses différents états ; les images vont dans `target/` pour être regardées.
    #[test]
    fn pages() {
        let base = Settings::default();
        let odd = Settings { hidden: [true, false, false, false, false, true, false], muted: [false, true, false, true], ..base.clone() };
        let (ready, refused) = (Agenda::Ready(Vec::new(), None), Agenda::Ready(Vec::new(), Some("Outlook")));
        let sample = |page: usize| match page {
            CLOCK => Some(cards::clock(&cards::Moment { hour: 16, minute: 5, weekday: 3, day: 23, month: 12 })),
            WEATHER => Some(cards::weather(Some(&cards::Weather { degrees: 7, night: false, sky: cards::Sky::Partly, label: "Éclaircies", next: "pluie à 18 h".into() }))),
            AGENDA => Some(cards::agenda(&Agenda::Missing, 0)),
            NOTIFICATIONS => Some(cards::notifications(&[])),
            GITHUB => Some(cards::github(None)),
            CLAUDE => Some(cards::claude((Some(42), Some(61)))),
            MUSIC => Some(cards::music_base(&cards::Track { title: "Rien en lecture".into(), artist: "Spotify".into(), ..Default::default() })),
            _ => None,
        };
        let check = |name: &str, panel: &Panel, facts: Facts| {
            let (image, zones) = view(panel, &facts);
            cards::tests::save(name, &image);
            for (i, a) in zones.iter().enumerate() {
                assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.w <= WIDTH as f32 && a.y + a.h <= HEIGHT as f32, "{name} : {:?} dépasse", a.action);
                assert_eq!(hit(&zones, (a.x + a.w / 2.0) as i32, (a.y + a.h / 2.0) as i32), Some(a.action), "{name} : zone recouverte");
                assert!(zones[..i].iter().all(|b| a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y), "{name} : {:?} chevauche", a.action);
            }
        };
        let facts = |page, settings, agenda, linked, failed: &[usize]| Facts { settings, card: sample(page), agenda, linked, login: Some("un-compte"), failed: std::array::from_fn(|i| failed.contains(&i)) };
        for page in 0..=GENERAL {
            let mut p = Panel { startup: true, ..Default::default() };
            p.enter(page, &base);
            check(&format!("page-{page}"), &p, facts(page, &base, &ready, [true, true], &[]));
            check(&format!("page-{page}-soucis"), &p, facts(page, &odd, &refused, [false, true], &[WEATHER, NOTIFICATIONS, GITHUB, CLAUDE]));
        }
        let mut p = Panel { page: WEATHER, focus: Some(Action::City(1)), keys: true, ..Default::default() };
        p.field.set("Saint-Den");
        p.search = Search::Found(vec![city("Saint-Denis", "Réunion"), city("Saint-Denis", "Seine-Saint-Denis, France"), city("Saint-Rémy-en-Bouzemont-Saint-Genest-et-Isson", "Marne, France"), city("Saint-Denis", "Aude, France")]);
        check("page-villes", &p, facts(WEATHER, &base, &ready, [true, true], &[]));
        p.focus = Some(Action::Field);
        p.search = Search::Waiting;
        check("page-recherche", &p, facts(WEATHER, &base, &ready, [true, true], &[]));
        let mut p = Panel { page: GITHUB, focus: Some(Action::Field), ..Default::default() };
        p.field.set("octocat");
        p.field.all = true;
        check("page-compte", &p, facts(GITHUB, &base, &ready, [true, true], &[]));
        let p = Panel { page: AGENDA, confirm: Some(0), focus: Some(Action::Remove(0)), keys: true, hover: Some(Action::Paste(1)), note: Some((true, "Il n’y a pas de lien iCal dans le presse-papiers. Copie d’abord le lien, puis reviens ici.".into())), ..Default::default() };
        check("page-retrait", &p, facts(AGENDA, &base, &ready, [true, false], &[]));
    }

    #[test]
    fn clavier() {
        let p = Panel { page: CLOCK, ..Default::default() };
        let s = Settings::default();
        let facts = Facts { settings: &s, card: None, agenda: &Agenda::Missing, linked: [false; 2], login: None, failed: [false; COUNT] };
        let zones = view(&p, &facts).1;
        let mut at = None;
        let tour: Vec<_> = (0..4).map(|_| { at = next(&zones, CLOCK, at, false); at.unwrap() }).collect();
        assert_eq!(tour, [Action::Page(CLOCK), Action::Show(CLOCK), Action::Close, Action::Page(CLOCK)]);
        assert_eq!(next(&zones, CLOCK, Some(Action::Page(CLOCK)), true), Some(Action::Close));
        assert_eq!(next(&zones, CLOCK, Some(Action::City(2)), false), Some(Action::Page(CLOCK)));
    }

    #[test]
    fn saisie() {
        let mut f = Field::default();
        f.set("Nîmes");
        f.go(Move::Left);
        f.go(Move::Left);
        f.erase(false);
        assert_eq!((f.text.as_str(), f.caret), ("Nîes", 3));
        f.go(Move::Home);
        f.erase(false);
        f.erase(true);
        f.erase(true);
        assert_eq!((f.text.as_str(), f.caret), ("es", 0));
        f.all = true;
        f.insert(" Pau\r\n");
        assert_eq!((f.text.as_str(), f.all), (" Pau", false));
        f.insert(&"x".repeat(200));
        assert_eq!(f.text.chars().count(), 60);
        f.all = true;
        f.erase(true);
        assert_eq!(f, Field::default());
        f.erase(true);
        f.go(Move::Right);
        assert_eq!(f, Field::default());
    }
}
