//! Fenêtre des paramètres et présentation du premier lancement : ce qu'elles montrent et leurs zones cliquables.
//! Comme les cartes, elles se dessinent et se testent hors écran.

use crate::cards::Agenda;
use crate::draw::{Canvas, DIM, HOT, OFF, ON, Weight::*, measure, mix};
use crate::update::VERSION;
use crate::settings::{APPS, City, NAMES, Settings};
use crate::{AGENDA, CLAUDE, CLOCK, COUNT, GITHUB, MUSIC, NOTIFICATIONS, WEATHER};

/// Les paramètres sont en largeur, avec un menu ; la présentation est en hauteur, une étape à la fois.
const SETTINGS: (i32, i32) = (600, 488);
const TOUR: (i32, i32) = (440, 560);
/// Le choix des modules est plus large : toutes les cartes y sont, à leur vraie taille.
const WALL: (i32, i32) = (860, 560);
/// Rang de cette étape.
pub const MODULES: usize = 1;
/// Dernière page, après celles des cartes.
pub const GENERAL: usize = COUNT;
pub const SERVICES: [&str; 2] = ["Google", "Outlook"];

/// Largeur du contenu, la même dans les deux fenêtres.
const WIDE: f32 = 376.0;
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
    /// Page d'installation de l'outil dont GitHub ou Claude a besoin.
    Tool(usize),
    /// Cherche une mise à jour, l'installe, ou montre ce qu'elle change.
    Check,
    Install,
    News,
    /// Présentation du premier lancement : la revoir, aller à une étape, avancer, reculer.
    Tour,
    Step(usize),
    Next,
    Back,
}

/// Où en est Luciole par rapport à la dernière version publiée.
#[derive(Clone, PartialEq, Debug)]
pub enum Version {
    Unknown,
    Checking,
    Current,
    Ready(String),
    Loading(String),
    Broken(&'static str),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Welcome,
    Modules,
    Setup(usize),
    Done,
}

/// Étapes de la présentation : seules les cartes choisies qui ont quelque chose à régler ont la leur.
pub fn steps(settings: &Settings) -> Vec<Step> {
    let setup = [WEATHER, AGENDA, NOTIFICATIONS, GITHUB].into_iter().filter(|card| !settings.hidden[*card]).map(Step::Setup);
    [Step::Welcome, Step::Modules].into_iter().chain(setup).chain([Step::Done]).collect()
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
    let stops: Vec<Action> = zones.iter().map(|z| z.action).filter(|a| !matches!(a, Action::Page(n) if *n != page) && !matches!(a, Action::Step(_))).collect();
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
    /// Outils présents sur ce PC, dont dépendent les cartes GitHub et Claude.
    pub gh: bool,
    pub claude: bool,
    /// Étape en cours de la présentation, si elle est ouverte.
    pub tour: Option<usize>,
}

impl Panel {
    pub fn enter(&mut self, page: usize, settings: &Settings) {
        let Self { hover, focus, keys, startup, gh, claude, tour, .. } = *self;
        *self = Self { page, hover, focus, keys, startup, gh, claude, tour, ..Default::default() };
        match page {
            WEATHER => self.field.set(settings.city.as_ref().map_or("", |c| &c.name)),
            GITHUB => self.field.set(&settings.github),
            _ => {}
        }
    }

    /// Va à une étape de la présentation.
    pub fn step(&mut self, step: usize, settings: &Settings) {
        let steps = steps(settings);
        let step = step.min(steps.len() - 1);
        self.tour = Some(step);
        self.enter(if let Step::Setup(card) = steps[step] { card } else { GENERAL }, settings);
    }
}

/// Ce que la fenêtre a besoin de savoir de l'application.
pub struct Facts<'a> {
    pub settings: &'a Settings,
    /// La carte de la page ouverte, telle qu'elle est sur le bureau.
    pub card: Option<Canvas>,
    /// Toutes les cartes, pour l'étape des modules ; vide ailleurs.
    pub all: &'a [Canvas],
    pub agenda: &'a Agenda,
    /// Services dont un lien est enregistré, dans l'ordre de `SERVICES`.
    pub linked: [bool; 2],
    pub login: Option<&'a str>,
    /// Cartes dont le dernier relevé n'a pas abouti.
    pub failed: [bool; COUNT],
    pub version: &'a Version,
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
    /// Bord gauche du contenu.
    left: f32,
    zones: Vec<Zone>,
    panel: &'a Panel,
}

impl Sheet<'_> {
    fn right(&self) -> f32 {
        self.left + WIDE
    }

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
            self.c.logo(logo, self.left as i32, y as i32 + 14);
        }
        let x = self.left + if logo.is_some() { 26.0 } else { 0.0 };
        self.label(x, y, self.right() - 56.0 - x, title, detail, DIM);
        self.toggle(self.right() - 44.0, y + 11.0, on, self.hot(action));
        self.zone(action, self.left - 8.0, y, WIDE + 16.0, ROW);
    }

    fn toggle(&mut self, left: f32, top: f32, on: bool, hot: bool) {
        self.c.pill(left, top, 44.0, 22.0, 7.0, if hot { HOVER } else { RAISED });
        for i in 0..21 {
            let (col, row) = (i % 7, i / 7);
            let (r, color) = match if on { col >= 4 } else { col <= 2 } {
                true if on => (2.1, ON),
                true => (1.7, 0x77777f),
                false => (0.8, 0x4a4a51),
            };
            self.c.disc(left + 7.0 + col as f32 * 5.0, top + 6.0 + row as f32 * 5.0, r, color);
        }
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
        self.c.pill(self.left, y, w, 36.0, 8.0, if active { DIM } else if self.hot(Action::Field) { 0x4a4a51 } else { OFF });
        self.c.pill(self.left + 1.0, y + 1.0, w - 2.0, 34.0, 7.0, 0x101012);
        let (x, base) = (self.left + 12.0, y + 22.5);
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
        self.zone(Action::Field, self.left, y, w, 36.0);
    }

    /// Un module : sa vraie carte, estompée s'il est éteint, avec son nom et son interrupteur. Tout le bloc se clique.
    fn module(&mut self, x: f32, y: f32, card: usize, image: &Canvas, on: bool) {
        let (action, w) = (Action::Show(card), image.w as f32);
        let hot = self.hot(action);
        if hot {
            self.c.pill(x - 6.0, y - 4.0, w + 12.0, 182.0, 16.0, RAISED);
        }
        self.c.paste(image, x as i32, y as i32, if on { 1.0 } else if hot { 0.45 } else { 0.25 });
        self.c.text(NAMES[card], x + 2.0, y + 167.0, 13.0, Semibold, if on { ON } else { DIM }, 0.0, w - 52.0);
        self.toggle(x + w - 44.0, y + 152.0, on, hot);
        self.zone(action, x - 6.0, y - 4.0, w + 12.0, 182.0);
    }

    /// Texte centré de la présentation.
    fn center(&mut self, y: f32, size: f32, strong: bool, text: &str) {
        let (weight, color) = if strong { (Semibold, ON) } else { (Regular, DIM) };
        let w = size_of(self.panel).0 as f32;
        self.c.text(text, w / 2.0, y, size, weight, color, 0.5, w - 64.0);
    }

    fn notes(&mut self, y: f32, lines: &[(&str, bool)]) {
        for (i, (line, trouble)) in lines.iter().enumerate() {
            self.c.text(line, self.left, y + i as f32 * 17.0, 11.5, Regular, if *trouble { HOT } else { DIM }, 0.0, WIDE);
        }
    }

    fn rule(&mut self, y: f32) {
        self.c.rect(self.left, y, WIDE, 1.0, RAISED);
    }
}

/// Neuf points, dont un allumé : l'icône de Luciole.
fn mark(c: &mut Canvas, x: f32, y: f32, step: f32, r: f32) {
    for i in 0..9 {
        let color = if i == 5 { HOT } else if matches!(i, 0 | 1 | 3 | 4) { ON } else { DIM };
        c.disc(x + (i % 3) as f32 * step, y + (i / 3) as f32 * step, if i == 5 { r * 1.3 } else { r }, color);
    }
}

/// Taille de la fenêtre, selon ce qu'elle montre.
fn size_of(panel: &Panel) -> (i32, i32) {
    match panel.tour {
        Some(MODULES) => WALL,
        Some(_) => TOUR,
        None => SETTINGS,
    }
}

pub fn view(panel: &Panel, facts: &Facts) -> (Canvas, Vec<Zone>) {
    let (w, h) = size_of(panel);
    let left = if panel.tour.is_some() { (w as f32 - WIDE) / 2.0 } else { 200.0 };
    let mut s = Sheet { c: Canvas::card(w, h), left, zones: Vec::new(), panel };
    match panel.tour {
        Some(step) => tour(&mut s, facts, step),
        None => page(&mut s, facts),
    }

    let (x, color) = (w as f32 - 34.0, if s.hot(Action::Close) { ON } else { DIM });
    for i in 0..5 {
        let d = i as f32 * 3.0;
        s.c.disc(x + d, 26.0 + d, 1.3, color);
        s.c.disc(x + 12.0 - d, 26.0 + d, 1.3, color);
    }
    s.zone(Action::Close, x - 10.0, 16.0, 32.0, 32.0);
    (s.c, s.zones)
}

/// Une page de paramètres.
fn page(s: &mut Sheet, facts: &Facts) {
    mark(&mut s.c, 25.0, 26.0, 5.0, 1.7);
    s.c.text("Luciole", 46.0, 36.0, 14.0, Semibold, ON, 0.0, 110.0);
    for i in 0..(SETTINGS.1 - 48) / 6 {
        s.c.disc(178.0, 27.0 + i as f32 * 6.0, 0.7, 0x3a3a40);
    }
    rail(s, facts);
    stage(s, facts);
    let panel = s.panel;
    let page = panel.page;
    let title = NAMES.get(page).copied().unwrap_or("Général");
    s.c.text(title, s.left, 37.0, 16.0, Semibold, ON, 0.0, 300.0);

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
        WEATHER | AGENDA | NOTIFICATIONS | GITHUB => setup(s, facts, page, below),
        CLAUDE if !panel.claude => {
            s.label(s.left, below, 250.0, "Claude Code introuvable", "La carte lit ton usage avec Claude Code", HOT);
            s.button(s.right(), below + 8.0, "L’installer", true, Action::Tool(CLAUDE));
        }
        CLAUDE => {
            s.notes(below + 28.0, &[("Grand anneau : session de 5 heures. Petit anneau : semaine.", false), ("Un anneau devient orange à partir de 80 %.", false)]);
            if facts.failed[CLAUDE] {
                s.notes(below + 74.0, &[("Claude Code ne répond pas. Vérifie qu’il est connecté.", true)]);
            }
        }
        _ => {
            s.switch(ROWS, None, "Lancer avec Windows", "", panel.startup, Action::Startup);
            s.rule(below);
            version(s, facts, below);
            s.rule(below + ROW);
            s.label(s.left, below + ROW, 220.0, "Présentation", "Choisir et régler les modules pas à pas", DIM);
            s.button(s.right(), below + ROW + 8.0, "Revoir", false, Action::Tour);
            s.rule(below + 2.0 * ROW);
            s.notes(below + 2.0 * ROW + 28.0, &[("Tes paramètres et tes liens d’agenda restent sur ce PC.", false)]);
        }
    }
}

/// Réglages propres à une carte, à partir de la hauteur `y`.
fn setup(s: &mut Sheet, facts: &Facts, card: usize, y: f32) {
    match card {
        WEATHER => weather(s, facts, y),
        AGENDA => agenda(s, facts, y),
        GITHUB => github(s, facts, y),
        _ if facts.failed[NOTIFICATIONS] => {
            s.label(s.left, y, 260.0, "Lecture bloquée", "Windows refuse l’accès aux notifications", HOT);
            s.button(s.right(), y + 8.0, "Autoriser", true, Action::Access);
        }
        _ => {
            for (i, name) in APPS.iter().enumerate() {
                s.switch(y + i as f32 * ROW, Some((i < 3).then_some(i)), name, "", !facts.settings.muted[i], Action::App(i));
            }
        }
    }
}

fn version(s: &mut Sheet, facts: &Facts, y: f32) {
    let ready = |v: &str| format!("La version {v} est disponible");
    let (detail, color) = match facts.version {
        Version::Unknown => ("Recherche automatique toutes les 2 heures".into(), DIM),
        Version::Checking => ("Recherche…".into(), DIM),
        Version::Current => ("C’est la dernière version".into(), DIM),
        Version::Ready(v) => (ready(v), HOT),
        Version::Loading(v) => (format!("Téléchargement de la version {v}…"), DIM),
        Version::Broken(why) => ((*why).into(), HOT),
    };
    s.label(s.left, y, 230.0, &format!("Version {VERSION}"), &detail, color);
    match facts.version {
        Version::Ready(_) => {
            let left = s.button(s.right(), y + 8.0, "Installer", true, Action::Install);
            s.button(left - 8.0, y + 8.0, "Nouveautés", false, Action::News);
        }
        Version::Checking | Version::Loading(_) => {}
        _ => _ = s.button(s.right(), y + 8.0, "Rechercher", false, Action::Check),
    }
}

/// Ligne de la colonne de gauche, avec son point.
fn entry(s: &mut Sheet, y: f32, title: &str, dot: Option<(f32, u32)>, open: bool, action: Action) {
    let hot = s.hot(action);
    if open || hot {
        s.c.pill(12.0, y, 154.0, 32.0, 8.0, if open { RAISED } else { 0x131315 });
    }
    if let Some((r, color)) = dot {
        s.c.disc(29.0, y + 16.0, r, color);
    }
    s.c.text(title, if dot.is_some() { 44.0 } else { 25.0 }, y + 20.5, 13.0, Regular, if open || hot { ON } else { DIM }, 0.0, 116.0);
    s.zone(action, 12.0, y, 154.0, 32.0);
}

/// Un champ de points que `light` éclaire, de 0 à 1 ; négatif : pas de point. Il s'efface vers le haut et le bas.
fn dots(c: &mut Canvas, top: f32, rows: i32, light: impl Fn(f32, f32) -> f32) {
    for i in 0..53 * rows {
        let (x, y) = (12.0 + (i % 53) as f32 * 8.0, top + (i / 53) as f32 * 8.0);
        let edge = ((i / 53 + 1).min(rows - i / 53) as f32 / 5.0).min(1.0);
        let power = light(x, y).min(1.0) * edge;
        if power >= 0.0 {
            c.disc(x, y, 0.4 + 0.4 * edge + 2.4 * power, mix(0x2b2b30, ON, power));
        }
    }
}

/// Lueur autour d'un point : 1 au centre, presque rien à la distance `reach`.
fn glow(x: f32, y: f32, cx: f32, cy: f32, reach: f32) -> f32 {
    (-3.0 * ((x - cx).powi(2) + (y - cy).powi(2)) / reach.powi(2)).exp()
}

/// Présentation du premier lancement : une étape à la fois, sans menu, pour ne pas la confondre avec les paramètres.
fn tour(s: &mut Sheet, facts: &Facts, at: usize) {
    let steps = steps(facts.settings);
    let Some(step) = steps.get(at) else { return };
    let middle = s.left + WIDE / 2.0;
    match step {
        Step::Welcome => {
            let (fx, fy) = (284.0, 168.0);
            // La luciole arrive de la gauche et laisse une traînée.
            let path = |x: f32| fy + 52.0 * ((fx - x) / 46.0).sin() * ((fx - x) / 200.0).clamp(0.0, 1.0);
            dots(&mut s.c, 64.0, 33, |x, y| match glow(x, y, fx, fy, 128.0) {
                _ if (x - fx).hypot(y - fy) < 20.0 => -1.0,
                near if x < fx => near.max(0.9 * x / fx * (-((y - path(x)) / 7.0).powi(2)).exp()),
                near => near,
            });
            s.c.disc(fx, fy, 12.0, HOT);
            s.center(378.0, 26.0, true, "Bienvenue");
            s.center(410.0, 13.0, false, "L’heure, la météo, ton agenda, ta musique :");
            s.center(430.0, 13.0, false, "de petits widgets qui se font oublier sur ton bureau.");
        }
        Step::Modules => {
            s.center(77.0, 20.0, true, "Choisis tes modules");
            let lacks = |here: bool, card: usize| !here && !facts.settings.hidden[card];
            let (text, color) = match (lacks(s.panel.gh, GITHUB), lacks(s.panel.claude, CLAUDE)) {
                (false, false) => ("Voici les cartes en taille réelle. Celles qui attendent tes informations montrent un exemple.", DIM),
                (true, false) => ("GitHub a besoin de l’outil gh, absent de ce PC.", HOT),
                (false, true) => ("Claude a besoin de Claude Code, absent de ce PC.", HOT),
                (true, true) => ("GitHub et Claude ont besoin d’outils absents de ce PC.", HOT),
            };
            s.c.text(text, middle, 98.0, 12.0, Regular, color, 0.5, 796.0);
            // Cinq colonnes de cartes carrées ; une carte large en occupe deux.
            for (card, column, row) in [(MUSIC, 0, 0), (CLOCK, 2, 0), (WEATHER, 3, 0), (GITHUB, 4, 0), (AGENDA, 0, 1), (NOTIFICATIONS, 2, 1), (CLAUDE, 4, 1)] {
                if let Some(image) = facts.all.get(card) {
                    s.module(32.0 + column as f32 * 162.0, 112.0 + row as f32 * 184.0, card, image, !facts.settings.hidden[card]);
                }
            }
        }
        Step::Setup(card) => {
            dots(&mut s.c, 60.0, 22, |x, y| 0.75 * glow(x, y, middle, 144.0, facts.card.as_ref().map_or(150.0, |c| c.w as f32 * 0.5 + 100.0)));
            if let Some(image) = &facts.card {
                s.c.paste(image, middle as i32 - image.w / 2, 70, 1.0);
            }
            let title = match *card {
                WEATHER => "Où es-tu ?",
                AGENDA => "Relie tes agendas",
                NOTIFICATIONS => "Qui peut te prévenir ?",
                _ => "Relie ton GitHub",
            };
            s.center(262.0, 20.0, true, title);
            setup(s, facts, *card, 276.0);
        }
        Step::Done => {
            desktop(s, facts);
            s.center(330.0, 26.0, true, "C’est prêt");
            s.center(360.0, 13.0, false, "Le point orange est l’icône de Luciole, près de l’horloge,");
            s.center(380.0, 13.0, false, "parfois derrière la flèche ^. Clique dessus pour tout régler.");
            s.rule(408.0);
            s.switch(409.0, None, "Lancer avec Windows", "", s.panel.startup, Action::Startup);
            s.rule(453.0);
        }
    }

    // Avancement : un point par étape, cliquable.
    for i in 0..steps.len() {
        let x = middle + (i as f32 - (steps.len() - 1) as f32 / 2.0) * 18.0;
        let (r, color) = match i.cmp(&at) {
            _ if s.hot(Action::Step(i)) && i != at => (3.0, ON),
            std::cmp::Ordering::Less => (2.4, ON),
            std::cmp::Ordering::Equal => (3.6, HOT),
            std::cmp::Ordering::Greater => (1.8, 0x5a5a62),
        };
        s.c.disc(x, 32.0, r, color);
        s.zone(Action::Step(i), x - 9.0, 16.0, 18.0, 32.0);
    }
    if at > 0 {
        let color = if s.hot(Action::Back) { ON } else { DIM };
        for i in -2..=2i32 {
            s.c.disc(24.0 + i.abs() as f32 * 3.0, 32.0 + i as f32 * 3.0, 1.3, color);
        }
        s.zone(Action::Back, 12.0, 16.0, 32.0, 32.0);
    }
    // Une étape pas encore remplie se passe d'un bouton discret, qui laisse la vedette au réglage.
    let (title, strong) = match step {
        Step::Welcome => ("Commencer", true),
        Step::Done => ("Terminer", true),
        Step::Setup(WEATHER) if facts.settings.city.is_none() => ("Plus tard", false),
        Step::Setup(AGENDA) if facts.linked == [false; 2] => ("Plus tard", false),
        Step::Setup(GITHUB) if !s.panel.gh => ("Plus tard", false),
        _ => ("Suivant", true),
    };
    let (back, ink) = match s.hot(Action::Next) {
        hot if strong => (if hot { 0xd0d0d6 } else { ON }, INK),
        hot => (if hot { HOVER } else { RAISED }, ON),
    };
    s.c.pill(s.left, 492.0, WIDE, 44.0, 12.0, back);
    s.c.text(title, middle, 519.0, 14.0, Semibold, ink, 0.5, WIDE);
    s.zone(Action::Next, s.left - 2.0, 490.0, WIDE + 4.0, 48.0);
}

/// Un écran en points : les cartes choisies à leur place, la barre des tâches, et l'icône de Luciole en orange.
fn desktop(s: &mut Sheet, facts: &Facts) {
    let places = crate::layout(std::array::from_fn(|card| !facts.settings.hidden[card]));
    let (left, top, step) = (92.0, 74.0, 8.0);
    let lit = |col: i32, row: i32| {
        places.iter().enumerate().any(|(card, place)| {
            let Some((line, x)) = place else { return false };
            let (from, wide) = (25 + if *x > 0 { 4 } else { 0 }, if crate::WIDTHS[card] < crate::COLUMN { 3 } else { 7 });
            (from..from + wide).contains(&col) && (1 + line * 4..4 + line * 4).contains(&row)
        })
    };
    s.c.pill(left - 12.0, top - 12.0, 32.0 * step + 24.0, 22.0 * step + 24.0, 12.0, OFF);
    s.c.pill(left - 11.0, top - 11.0, 32.0 * step + 22.0, 22.0 * step + 22.0, 11.0, INK);
    for i in 0..33 * 23 {
        let (col, row) = (i % 33, i / 33);
        let (r, color) = match row {
            22 if col == 28 => (3.4, HOT),
            22 if (30..32).contains(&col) || (13..20).contains(&col) => (1.8, DIM),
            21 | 22 => continue,
            _ if lit(col, row) => (2.8, ON),
            _ => (0.8, 0x2b2b30),
        };
        s.c.disc(left + col as f32 * step, top + row as f32 * step, r, color);
    }
}

/// Colonne de gauche : une ligne par carte. Le point dit si elle est affichée, ou en orange si elle a besoin d'aide.
fn rail(s: &mut Sheet, facts: &Facts) {
    for (card, name) in NAMES.iter().enumerate() {
        let dot = match facts.settings.hidden[card] {
            _ if facts.trouble(card) => (2.6, HOT),
            false => (2.6, ON),
            true => (1.8, 0x4a4a51),
        };
        entry(s, 60.0 + card as f32 * 34.0, name, Some(dot), s.panel.page == card, Action::Page(card));
    }
    let y = SETTINGS.1 as f32 - 48.0;
    entry(s, y, "Général", None, s.panel.page == GENERAL, Action::Page(GENERAL));
    let update = matches!(facts.version, Version::Ready(_));
    s.c.text(VERSION, 154.0, y + 20.5, 11.0, Regular, if update { HOT } else { DIM }, 1.0, 60.0);
}

/// Aperçu : la vraie carte sur un bout de bureau, estompée si elle est cachée.
fn stage(s: &mut Sheet, facts: &Facts) {
    s.c.pill(s.left, 56.0, WIDE, 172.0, 10.0, 0x141416);
    for i in 0..46 * 20 {
        s.c.disc(208.0 + (i % 46) as f32 * 8.0, 66.0 + (i / 46) as f32 * 8.0, 0.8, 0x2b2b30);
    }
    match &facts.card {
        Some(card) => s.c.paste(card, s.left as i32 + (WIDE as i32 - card.w) / 2, 68, if facts.settings.hidden[s.panel.page] { 0.3 } else { 1.0 }),
        None => mark(&mut s.c, 354.0, 108.0, 34.0, 11.0),
    }
}

fn weather(s: &mut Sheet, facts: &Facts, y: f32) {
    s.c.text("Ville", s.left, y + 21.0, 12.0, Regular, DIM, 0.0, 200.0);
    s.field(y + 30.0, WIDE, "Cherche une ville");
    let region = facts.settings.city.as_ref().map_or("Écris les premières lettres, puis choisis dans la liste.", |c| &c.region);
    let (below, list_top) = (y + 88.0, y + 70.0);
    match &s.panel.search {
        Search::Idle if facts.trouble(WEATHER) => s.notes(below, &[("Pas de réponse d’Open-Meteo. Nouvel essai automatique.", true)]),
        Search::Idle => s.notes(below, &[(region, false), ("Prévisions d’Open-Meteo, relues toutes les 30 minutes.", false)]),
        Search::Waiting => s.notes(below, &[("Recherche…", false)]),
        Search::Failed => s.notes(below, &[("Pas de réponse. Vérifie ta connexion à Internet.", true)]),
        Search::Found(list) if list.is_empty() => s.notes(below, &[("Aucune ville trouvée. Écris au moins trois lettres.", false)]),
        Search::Found(list) => {
            for (i, city) in list.iter().enumerate() {
                let (action, y) = (Action::City(i), list_top + i as f32 * 30.0);
                if s.hot(action) || s.panel.focus == Some(action) {
                    s.c.pill(s.left, y, WIDE, 30.0, 8.0, RAISED);
                }
                let w = measure(&city.name, 13.0, Regular).min(200.0);
                s.c.text(&city.name, s.left + 12.0, y + 19.5, 13.0, Regular, ON, 0.0, 200.0);
                s.c.text(&city.region, s.left + 20.0 + w, y + 19.5, 12.0, Regular, DIM, 0.0, WIDE - 32.0 - w);
                s.zone(action, s.left, y, WIDE, 30.0);
            }
        }
    }
}

fn agenda(s: &mut Sheet, facts: &Facts, top: f32) {
    for (i, service) in SERVICES.iter().enumerate() {
        let y = top + i as f32 * 48.0 + 2.0;
        let (linked, refused) = (facts.linked[i], facts.refused(i));
        let state = match () {
            _ if refused => "Lien refusé",
            _ if linked => "Relié",
            _ => "Pas relié",
        };
        s.label(s.left, y, 120.0, service, state, if refused { HOT } else { DIM });
        let left = s.button(s.right(), y + 8.0, if linked && !refused { "Remplacer" } else { "Coller le lien" }, !linked || refused, Action::Paste(i));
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
            s.notes(top + 126.0, &[(first, *trouble), (second, *trouble)]);
        }
        None if facts.linked == [true; 2] && !(0..2).any(|i| facts.refused(i)) => s.notes(top + 126.0, &[("Agendas relus toutes les 15 minutes.", false), ("Un rendez-vous présent dans les deux n’apparaît qu’une fois.", false)]),
        None => s.notes(top + 126.0, &[("Copie le lien iCal de ton agenda, puis clique sur « Coller le lien ».", false), ("Un rendez-vous présent dans les deux agendas n’apparaît qu’une fois.", false)]),
    }
}

fn github(s: &mut Sheet, facts: &Facts, y: f32) {
    if !s.panel.gh {
        s.label(s.left, y, 250.0, "Outil gh introuvable", "La carte lit GitHub avec l’outil officiel gh", HOT);
        s.button(s.right(), y + 8.0, "L’installer", true, Action::Tool(GITHUB));
        s.notes(y + 72.0, &[("Une fois installé, connecte-le avec la commande « gh auth login »,", false), ("puis rouvre cette fenêtre.", false)]);
        return;
    }
    let below = y + 88.0;
    s.c.text("Compte suivi", s.left, y + 21.0, 12.0, Regular, DIM, 0.0, 200.0);
    let changed = s.panel.field.text.trim() != facts.settings.github;
    let mut w = WIDE;
    if changed {
        w = s.button(s.right(), y + 34.0, "Valider", true, Action::Apply) - 8.0 - s.left;
    }
    s.field(y + 30.0, w, "Ton compte connecté");
    let known = facts.login.map(|l| format!("Contributions de {l}."));
    match &s.panel.note {
        Some((trouble, text)) => s.notes(below, &[(text, *trouble)]),
        None if facts.trouble(GITHUB) => s.notes(below, &[("GitHub ne répond pas pour ce compte.", true), ("Vérifie le nom, ou connecte l’outil gh avec « gh auth login ».", false)]),
        None => s.notes(below, &[(known.as_deref().unwrap_or("En attente de GitHub…"), false), ("Laisse vide pour suivre le compte connecté à l’outil gh.", false)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards;

    fn city(name: &str, region: &str) -> City {
        City { name: name.into(), region: region.into(), latitude: 0.0, longitude: 0.0 }
    }

    /// Les mêmes images sur un écran réglé à 150 %, ou à `ECHELLE` ; seul, car l'échelle vaut pour tout le programme : `cargo test -- --ignored echelle`.
    #[test]
    #[ignore]
    fn echelle() {
        crate::draw::set_scale(std::env::var("ECHELLE").ok().and_then(|e| e.parse().ok()).unwrap_or(150));
        pages();
        cards::tests::apercus();
        cards::tests::apercus_flux();
    }

    /// Chaque page, dans ses différents états ; les images vont dans `target/` pour être regardées.
    #[test]
    fn pages() {
        let base = Settings { city: Some(city("Nantes", "Loire-Atlantique, France")), ..Default::default() };
        let odd = Settings { hidden: [true, false, false, false, false, true, false], muted: [false, true, false, true], ..base.clone() };
        let (ready, refused) = (Agenda::Ready(Vec::new(), None), Agenda::Ready(Vec::new(), Some("Outlook")));
        let sample = |page: usize| match page {
            CLOCK => Some(cards::clock(&cards::Moment { hour: 16, minute: 5, weekday: 3, day: 23, month: 12 })),
            WEATHER => Some(cards::weather(Some(&cards::Weather { degrees: 7, night: false, sky: cards::Sky::Partly, label: "Éclaircies", next: "pluie à 18 h".into() }), true)),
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
                assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.w <= size_of(panel).0 as f32 && a.y + a.h <= size_of(panel).1 as f32, "{name} : {:?} dépasse", a.action);
                assert_eq!(hit(&zones, (a.x + a.w / 2.0) as i32, (a.y + a.h / 2.0) as i32), Some(a.action), "{name} : zone recouverte");
                assert!(zones[..i].iter().all(|b| a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y), "{name} : {:?} chevauche", a.action);
            }
        };
        let version = Version::Current;
        let wall: Vec<Canvas> = (0..COUNT).map(|card| cards::example(card, 872)).collect();
        let facts = |page, settings, agenda, linked, failed: &[usize]| Facts { version: &version, settings, card: sample(page), all: &wall, agenda, linked, login: Some("un-compte"), failed: std::array::from_fn(|i| failed.contains(&i)) };
        for page in 0..=GENERAL {
            let mut p = Panel { startup: true, gh: true, claude: true, ..Default::default() };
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
        let mut p = Panel { page: GITHUB, gh: true, focus: Some(Action::Field), ..Default::default() };
        p.field.set("octocat");
        p.field.all = true;
        check("page-compte", &p, facts(GITHUB, &base, &ready, [true, true], &[]));
        let p = Panel { page: AGENDA, confirm: Some(0), focus: Some(Action::Remove(0)), keys: true, hover: Some(Action::Paste(1)), note: Some((true, "Il n’y a pas de lien iCal dans le presse-papiers. Copie d’abord le lien, puis reviens ici.".into())), ..Default::default() };
        check("page-retrait", &p, facts(AGENDA, &base, &ready, [true, false], &[]));
        for page in [GITHUB, CLAUDE] {
            check(&format!("page-{page}-outil"), &Panel { page, ..Default::default() }, facts(page, &base, &ready, [true, true], &[]));
        }
        for (name, version) in [("prete", Version::Ready("1.12.0".into())), ("telecharge", Version::Loading("1.12.0".into())), ("echec", Version::Broken("Le téléchargement n’a pas abouti")), ("cherche", Version::Checking)] {
            check(&format!("version-{name}"), &Panel { page: GENERAL, ..Default::default() }, Facts { version: &version, ..facts(GENERAL, &base, &ready, [true, true], &[]) });
        }
        // La présentation, avec tous les outils puis comme sur un PC tout neuf.
        let empty = Settings::default();
        for (name, settings, tools) in [("accueil", &base, true), ("neuf", &empty, false)] {
            for (i, step) in steps(settings).into_iter().enumerate() {
                let mut p = Panel { startup: true, gh: tools, claude: tools, ..Default::default() };
                p.step(i, settings);
                assert_eq!(p.page, if let Step::Setup(card) = step { card } else { GENERAL });
                check(&format!("{name}-{i}"), &p, facts(p.page, settings, &Agenda::Missing, [false; 2], &[]));
            }
        }
        let mut p = Panel { keys: true, focus: Some(Action::Show(GITHUB)), hover: Some(Action::Show(WEATHER)), ..Default::default() };
        p.step(1, &odd);
        check("accueil-choix", &p, facts(GENERAL, &odd, &ready, [false; 2], &[]));
        p.step(5, &odd);
        check("accueil-fin", &p, facts(GENERAL, &odd, &ready, [false; 2], &[]));
        let mut p = Panel { gh: true, ..Default::default() };
        p.step(2, &base);
        p.search = Search::Found(vec![city("Nantes", "Loire-Atlantique, France"); 4]);
        check("accueil-villes", &p, facts(WEATHER, &base, &ready, [false; 2], &[]));
    }

    #[test]
    fn clavier() {
        let p = Panel { page: CLOCK, ..Default::default() };
        let s = Settings::default();
        let facts = Facts { version: &Version::Unknown, settings: &s, card: None, all: &[], agenda: &Agenda::Missing, linked: [false; 2], login: None, failed: [false; COUNT] };
        let zones = view(&p, &facts).1;
        let mut at = None;
        let tour: Vec<_> = (0..4).map(|_| { at = next(&zones, CLOCK, at, false); at.unwrap() }).collect();
        assert_eq!(tour, [Action::Page(CLOCK), Action::Show(CLOCK), Action::Close, Action::Page(CLOCK)]);
        assert_eq!(next(&zones, CLOCK, Some(Action::Page(CLOCK)), true), Some(Action::Close));
        assert_eq!(next(&zones, CLOCK, Some(Action::City(2)), false), Some(Action::Page(CLOCK)));
    }

    #[test]
    fn etapes() {
        let mut s = Settings::default();
        assert_eq!(steps(&s).len(), 7);
        (s.hidden[WEATHER], s.hidden[GITHUB], s.hidden[MUSIC]) = (true, true, true);
        assert_eq!(steps(&s), [Step::Welcome, Step::Modules, Step::Setup(AGENDA), Step::Setup(NOTIFICATIONS), Step::Done]);
        let mut p = Panel::default();
        p.step(99, &s);
        assert_eq!(p.tour, Some(4));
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
