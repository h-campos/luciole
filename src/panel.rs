//! Fenêtre des paramètres et présentation du premier lancement : ce qu'elles montrent et leurs zones cliquables.
//! Comme les cartes, elles se dessinent et se testent hors écran.

use crate::agenda::Event;
use crate::cards::{Agenda, summary};
use crate::apps::App;
use crate::lang::{Both, Lang, say, t, tf};
use crate::layout::{self, Layout, Place};
use crate::draw::{Canvas, DIM, HOT, OFF, ON, Weight::*, measure, mix};
use crate::update::VERSION;
use crate::settings::{City, Settings, name};
use crate::usage::{Access, Failure, SOURCES, States, shown as shown_ais};
use crate::machine::Battery;
use crate::tasks::{Tasks, check};
use crate::{AGENDA, AI, BATTERIES, CLOCK, COUNT, EXTRA, GITHUB, MUSIC, NOTIFICATIONS, PC, POMODORO, TODO, WEATHER, YEAR, agenda as dates, cards, year};

/// Les paramètres sont en largeur, avec un menu ; la présentation est en hauteur, une étape à la fois.
const SETTINGS: (i32, i32) = (600, 560);
const TOUR: (i32, i32) = (440, 560);
/// Le choix des modules est plus large : toutes les cartes y sont, à leur vraie taille.
const WALL: (i32, i32) = (860, 560);
/// Applications par page.
const CHIPS: usize = 8;
/// Tâches par page, et leur hauteur.
const LINES: usize = 6;
const LINE: f32 = 28.0;
/// Hauteur d'une rangée d'applications.
const PITCH: f32 = 40.0;
/// Rang de cette étape, et de la suivante avec les autres modules.
pub const MODULES: usize = 1;
pub const MORE: usize = 2;
/// Les pages de l'application, dans l'ordre du menu, après celles des modules.
pub const LAYOUT: usize = COUNT;
pub const GENERAL: usize = COUNT + 1;
const PAGES: [Both; 2] = [("Disposition", "Layout"), ("Général", "General")];
pub const LAST: usize = COUNT + PAGES.len() - 1;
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
    /// Affiche ou tait les notifications d'une application de la liste.
    App(usize),
    /// Page suivante ou précédente de cette liste, ou mois du calendrier.
    Turn(bool),
    /// Un cran de plus ou de moins pour une durée du Pomodoro.
    Knob(usize, bool),
    /// Coche une tâche, ou la retire.
    Task(usize),
    Drop(usize),
    /// Choisit le jour attendu par la carte Année, ou l'oublie.
    Day(i64),
    NoDay,
    Field,
    Apply,
    City(usize),
    /// Relie un agenda, ou arrête d'attendre ce que demande le guide ouvert.
    Link(usize),
    /// Montre ou cache une IA, ou ouvre son guide si elle n'est pas reliée.
    Ai(usize),
    /// Efface la clé d'une API.
    Forget(usize),
    /// Une carte de la disposition : se glisse, ou se choisit d'un clic.
    Tile(usize),
    /// Une ou deux colonnes pour une carte.
    Wide(usize, bool),
    /// Coin de l'écran : à gauche, en bas.
    Corner(bool, bool),
    /// Remet la disposition d'origine.
    Reset,
    /// Ouvre une page web du guide.
    Visit(usize),
    Remove(usize),
    /// Ouvre la page de Windows qui autorise la lecture des notifications.
    Access,
    Startup,
    Lang(Lang),
    /// Page d'installation de l'outil dont la carte GitHub a besoin.
    Gh,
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
    /// Les modules éteints d'origine.
    More,
    Setup(usize),
    Done,
}

/// Étapes de la présentation : seules les cartes choisies qui ont quelque chose à régler ont la leur.
pub fn steps(settings: &Settings) -> Vec<Step> {
    let setup = [WEATHER, AGENDA, NOTIFICATIONS, GITHUB, AI].into_iter().filter(|card| !settings.hidden[*card]).map(Step::Setup);
    [Step::Welcome, Step::Modules, Step::More].into_iter().chain(setup).chain([Step::Done]).collect()
}

pub struct Zone {
    pub action: Action,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// La dernière zone dessinée est au-dessus des autres.
pub fn hit(zones: &[Zone], x: i32, y: i32) -> Option<Action> {
    let (x, y) = (x as f32, y as f32);
    zones.iter().rev().find(|z| x >= z.x && x < z.x + z.w && y >= z.y && y < z.y + z.h).map(|z| z.action)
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

/// Carte tenue à la souris dans la disposition.
#[derive(Clone, Copy)]
pub struct Drag {
    pub card: usize,
    /// Coin haut gauche de la carte dans la fenêtre, et sa distance à la souris.
    at: (f32, f32),
    hold: (f32, f32),
    /// La souris a assez bougé pour que ce ne soit plus un clic.
    pub moved: bool,
}

/// L'écran en réduction : sa place dans la fenêtre, sa taille et son échelle.
struct Board {
    x: f32,
    y: f32,
    size: (f32, f32),
    k: f32,
}

/// La fenêtre prend jusqu'aux deux tiers de l'écran, pour des cartes à peu près à moitié de leur taille.
fn board((w, h): (f32, f32)) -> Board {
    let k = (((w * 2.0 / 3.0).max(860.0) - 224.0) / w).min(((h * 0.72).max(488.0) - 126.0) / h).min(0.55);
    let size = (w * k, h * k);
    Board { x: (200.0 + (size.0.max(NARROW) - size.0) / 2.0).round(), y: 56.0, size, k }
}

/// Largeur du contenu de la disposition sur un tout petit écran.
const NARROW: f32 = 500.0;

/// Échelle des cartes dans la disposition, pour un écran de cette taille.
pub fn reduction(screen: (f32, f32)) -> f32 {
    board(screen).k
}

/// Cette étape montre des cartes à leur vraie taille.
pub fn walled(tour: Option<usize>) -> bool {
    matches!(tour, Some(MODULES | MORE))
}

pub fn shown(settings: &Settings) -> [bool; COUNT] {
    settings.hidden.map(|hidden| !hidden)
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
    /// Le curseur clignote : `true` quand il se voit.
    pub caret: bool,
    /// Page de la liste des applications ou des tâches.
    pub sheet: usize,
    /// Mois montré par le calendrier, compté depuis l'an 0 ; `None` tant qu'on n'en a pas changé.
    pub month: Option<i64>,
    /// Guide ouvert, par son rang dans `GUIDES` : on attend un lien, une clé ou un outil.
    pub wait: Option<usize>,
    /// API qu'on vient d'éteindre, et dont la clé peut s'effacer.
    pub forget: Option<usize>,
    /// Lien d'agenda dont le retrait attend un second clic.
    pub confirm: Option<usize>,
    /// Réponse à la dernière action ; `true` si c'est un problème.
    pub note: Option<(bool, String)>,
    pub startup: bool,
    /// L'outil dont dépend la carte GitHub est sur ce PC.
    pub gh: bool,
    /// Étape en cours de la présentation, si elle est ouverte.
    pub tour: Option<usize>,
    /// Carte dont la disposition montre la largeur, et celle qu'on fait glisser.
    pub pick: usize,
    pub drag: Option<Drag>,
    /// Avant et après le dernier changement de largeur : revenir en arrière remet tout en place.
    pub undo: Option<(Layout, Layout)>,
}

impl Panel {
    /// La carte choisie, ou la première si elle est éteinte.
    pub fn picked(&self, settings: &Settings) -> usize {
        if settings.hidden.get(self.pick) == Some(&true) { settings.hidden.iter().position(|h| !h).unwrap_or(0) } else { self.pick }
    }

    /// Prend une carte à la souris.
    pub fn grab(&mut self, card: usize, x: i32, y: i32, settings: &Settings, screen: (f32, f32)) {
        let b = board(screen);
        let places = settings.layout.arrange(shown(settings), layout::grid(screen.0, screen.1));
        if let Some(place) = places[card] {
            let (left, top) = settings.layout.origin(place, b.size, b.k);
            let at = (b.x + left, b.y + top);
            self.drag = Some(Drag { card, at, hold: (x as f32 - at.0, y as f32 - at.1), moved: false });
        }
    }

    pub fn pull(&mut self, x: i32, y: i32) {
        if let Some(drag) = &mut self.drag {
            let at = (x as f32 - drag.hold.0, y as f32 - drag.hold.1);
            if drag.moved || (at.0 - drag.at.0).hypot(at.1 - drag.at.1) > 4.0 {
                (drag.at, drag.moved) = (at, true);
            }
        }
    }

    /// La disposition si on lâchait la carte maintenant.
    pub fn dropped(&self, settings: &Settings, screen: (f32, f32)) -> Layout {
        let layout = &settings.layout;
        let Some(drag) = self.drag.filter(|d| d.moved) else { return layout.clone() };
        let b = board(screen);
        let to = layout.nearest(layout.places[drag.card].span(), (drag.at.0 - b.x, drag.at.1 - b.y), b.size, b.k);
        layout.shift(shown(settings), layout::grid(screen.0, screen.1), drag.card, to)
    }

    /// Clic dans le champ, à l'abscisse `x` de la fenêtre : le premier sélectionne tout, le suivant place le curseur.
    pub fn point(&mut self, x: i32, again: bool) {
        let left = if self.tour.is_some() { 32.0 } else { 200.0 };
        let at = x as f32 - left - 12.0;
        let field = &mut self.field;
        field.all = !again;
        if again {
            let ends = field.text.char_indices().map(|(i, _)| i).chain([field.text.len()]);
            field.caret = ends.min_by_key(|i| (measure(&field.text[..*i], 13.0, Regular) - at).abs() as i32).unwrap_or(0);
        }
    }

    /// Tourne la page de la liste ouverte, qui compte `count` lignes.
    pub fn turn(&mut self, forward: bool, count: usize) {
        let last = count.div_ceil(if self.page == TODO { LINES } else { CHIPS }).max(1) - 1;
        self.sheet = if forward { (self.sheet + 1).min(last) } else { self.sheet.min(last).saturating_sub(1) };
    }

    pub fn enter(&mut self, page: usize, settings: &Settings) {
        let Self { hover, focus, keys, startup, gh, tour, pick, .. } = *self;
        *self = Self { page, hover, focus, keys, startup, gh, tour, pick, ..Default::default() };
        match page {
            WEATHER => self.field.set(settings.city.as_ref().map_or("", |c| &c.name)),
            GITHUB => self.field.set(&settings.github),
            YEAR => self.field.set(settings.target.as_ref().map_or("", |t| &t.name)),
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
    /// Toutes les cartes, pour l'étape des modules et, en réduction, pour la disposition ; vide ailleurs.
    pub all: &'a [Canvas],
    /// Celles qui sont sur le bureau en ce moment.
    pub seen: [bool; COUNT],
    /// Taille de l'écran sans la barre des tâches, à 100 %.
    pub screen: (f32, f32),
    pub agenda: &'a Agenda,
    /// Services dont un lien est enregistré, dans l'ordre de `SERVICES`.
    pub linked: [bool; 2],
    pub ais: &'a States,
    pub login: Option<&'a str>,
    /// Cartes dont le dernier relevé n'a pas abouti.
    pub failed: [bool; COUNT],
    pub version: &'a Version,
    /// Applications qui envoient des notifications ; `None` tant qu'elles ne sont pas lues.
    pub apps: Option<&'a [App]>,
    pub tasks: &'a Tasks,
    pub batteries: &'a [Battery],
    pub today: i64,
}

impl Facts<'_> {
    fn refused(&self, service: usize) -> bool {
        matches!(self.agenda, Agenda::Ready(_, Some(s)) if *s == SERVICES[service])
    }

    /// Une carte affichée qui demande de l'aide.
    fn trouble(&self, card: usize) -> bool {
        let own = match card {
            AGENDA => (0..2).any(|s| self.refused(s)),
            AI => shown_ais(self.ais, &self.settings.asleep).iter().any(|(_, state)| state.failure.is_some()),
            _ => false,
        };
        !self.settings.hidden[card] && (self.failed[card] || own)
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

    /// Ligne à interrupteur ; toute la ligne se clique.
    fn switch(&mut self, y: f32, title: &str, detail: &str, on: bool, action: Action) {
        self.label(self.left, y, WIDE - 56.0, title, detail, DIM);
        self.toggle(self.right() - 44.0, y + 11.0, on, self.hot(action));
        self.zone(action, self.left - 8.0, y, WIDE + 16.0, ROW);
    }

    fn toggle(&mut self, left: f32, top: f32, on: bool, hot: bool) {
        // Un bouton plein qui glisse sur une piste de points : un carré de points passerait pour une poignée.
        self.c.pill(left, top, 44.0, 22.0, 7.0, if hot { HOVER } else { RAISED });
        for i in 0..12 {
            let (x, y) = ((i % 4) as f32 * 5.0, (i / 4) as f32 * 5.0);
            self.c.disc(left + if on { 7.0 } else { 22.0 } + x, top + 6.0 + y, if on { 1.3 } else { 0.8 }, if on { 0x9a9aa2 } else { 0x5a5a62 });
        }
        self.c.pill(left + if on { 25.0 } else { 3.0 }, top + 3.0, 16.0, 16.0, 5.0, if on { ON } else { 0x77777f });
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
            self.c.text(hint, x + 4.0, base, 13.0, Regular, 0x77777f, 0.0, w - 24.0);
        }
        self.c.text(&f.text, x, base, 13.0, Regular, ON, 0.0, w - 24.0);
        if active && self.panel.caret {
            let at = measure(if f.all { &f.text } else { &f.text[..f.caret] }, 13.0, Regular).min(w - 24.0);
            self.c.rect((x + at).round(), y + 9.0, 2.0, 18.0, HOT);
        }
        self.zone(Action::Field, self.left, y, w, 36.0);
    }

    /// Une valeur entre un moins et un plus.
    fn knob(&mut self, y: f32, title: &str, value: &str, i: usize) {
        self.label(self.left, y, 200.0, title, "", DIM);
        let right = self.right();
        for more in [false, true] {
            let (x, action) = (if more { right - 28.0 } else { right - 126.0 }, Action::Knob(i, more));
            self.c.pill(x, y + 8.0, 28.0, 28.0, 8.0, if self.hot(action) { HOVER } else { RAISED });
            self.c.rect(x + 9.0, y + 21.0, 10.0, 2.0, ON);
            if more {
                self.c.rect(x + 13.0, y + 17.0, 2.0, 10.0, ON);
            }
            self.zone(action, x - 2.0, y + 6.0, 32.0, 32.0);
        }
        self.c.text(value, right - 63.0, y + 26.5, 13.0, Semibold, ON, 0.5, 66.0);
    }

    /// Le numéro de la page et ses deux flèches, à droite.
    fn pager(&mut self, y: f32, page: usize, pages: usize) {
        self.c.text(&format!("{} / {pages}", page + 1), self.right() - 36.0, y, 11.5, Regular, DIM, 0.5, 60.0);
        for (x, forward, on) in [(self.right() - 66.0, false, page > 0), (self.right() - 6.0, true, page + 1 < pages)] {
            self.turner(x, y - 4.0, forward, on);
        }
    }

    fn turner(&mut self, x: f32, y: f32, forward: bool, on: bool) {
        let action = Action::Turn(forward);
        self.arrow(x, y, forward, if !on { 0x3a3a40 } else if self.hot(action) { ON } else { DIM });
        if on {
            self.zone(action, x - 12.0, y - 12.0, 24.0, 24.0);
        }
    }

    /// Un module : sa vraie carte, estompée s'il est éteint, avec son nom et son interrupteur. Tout le bloc se clique.
    fn module(&mut self, x: f32, y: f32, card: usize, image: &Canvas, on: bool) {
        let (action, w) = (Action::Show(card), image.w as f32);
        let hot = self.hot(action);
        if hot {
            self.c.pill(x - 6.0, y - 4.0, w + 12.0, 182.0, 16.0, RAISED);
        }
        // Éteints d'origine, les modules en plus doivent quand même se lire pour donner envie.
        let off = if card >= EXTRA { 0.5 } else { 0.25 };
        self.c.paste(image, x as i32, y as i32, if on { 1.0 } else if hot { off + 0.2 } else { off });
        self.c.text(name(card), x + 2.0, y + 167.0, 13.0, Semibold, if on { ON } else { DIM }, 0.0, w - 52.0);
        self.toggle(x + w - 44.0, y + 152.0, on, hot);
        self.zone(action, x - 6.0, y - 4.0, w + 12.0, 182.0);
    }

    /// Fond d'un choix qui s'allume ou s'éteint d'un clic : plein, ou un simple contour.
    fn plate(&mut self, x: f32, y: f32, w: f32, on: bool, action: Action) {
        let hot = self.hot(action);
        self.c.pill(x, y, w, 34.0, 9.0, if on && hot { HOVER } else { RAISED });
        if !on {
            self.c.pill(x + 1.0, y + 1.0, w - 2.0, 32.0, 8.0, if hot { 0x131315 } else { INK });
        }
    }

    /// Une application, allumée ou éteinte d'un clic.
    fn chip(&mut self, x: f32, y: f32, w: f32, app: &App, on: bool, action: Action) {
        self.plate(x, y, w, on, action);
        let color = if on { ON } else { DIM };
        self.c.logo(&app.logo, x as i32 + 11, y as i32 + 9, color);
        self.c.text(&app.name, x + 34.0, y + if app.blocked { 15.0 } else { 21.0 }, 12.0, Regular, color, 0.0, if app.blocked { w - 44.0 } else { w - 68.0 });
        if app.blocked {
            self.c.text(t("Coupée dans Windows", "Muted in Windows"), x + 34.0, y + 27.5, 10.0, Regular, DIM, 0.0, w - 42.0);
        } else {
            self.tick(x + w - 23.0, y + 11.5, on);
        }
        self.zone(action, x, y, w, 34.0);
    }

    /// Coche en points si c'est allumé, sinon un petit plus : de quoi l'ajouter.
    fn tick(&mut self, x: f32, y: f32, on: bool) {
        let (dots, r, color): (&[(i32, i32)], f32, u32) = if on {
            (&[(0, 2), (1, 3), (2, 4), (3, 3), (4, 2), (5, 1)], 1.5, ON)
        } else {
            (&[(1, 2), (2, 2), (3, 2), (2, 1), (2, 3), (4, 2), (0, 2), (2, 0), (2, 4)], 1.0, 0x77777f)
        };
        for (col, row) in dots {
            self.c.disc(x + *col as f32 * 2.3, y + *row as f32 * 2.3, r, color);
        }
    }

    /// Une ou deux colonnes, sur la carte elle-même ; `x` est le milieu.
    fn columns(&mut self, x: f32, y: f32, card: usize, wide: bool) {
        self.c.pill(x - 32.0, y - 1.0, 64.0, 24.0, 8.0, 0x3a3a40);
        self.c.pill(x - 31.0, y, 62.0, 22.0, 7.0, INK);
        for two in [false, true] {
            let (left, action) = (x - 29.0 + if two { 29.0 } else { 0.0 }, Action::Wide(card, two));
            let (active, hot) = (wide == two, self.hot(action));
            if active || hot {
                self.c.pill(left, y + 2.0, 29.0, 18.0, 5.0, if active { ON } else { HOVER });
            }
            for i in 0..if two { 2 } else { 1 } {
                let from = left + if two { 7.0 } else { 11.0 } + i as f32 * 8.0;
                self.c.pill(from, y + 6.0, 7.0, 10.0, 2.0, if active { INK } else if hot { ON } else { DIM });
            }
            self.zone(action, left, y, 29.0, 22.0);
        }
    }

    /// Petite flèche en points, centrée.
    fn arrow(&mut self, x: f32, y: f32, forward: bool, color: u32) {
        for i in -2..=2i32 {
            let d = i.abs() as f32 * 3.0 - 3.0;
            self.c.disc(if forward { x - d } else { x + d }, y + i as f32 * 3.0, 1.3, color);
        }
    }

    /// Texte centré de la présentation.
    fn center(&mut self, y: f32, size: f32, strong: bool, text: &str) {
        let (weight, color) = if strong { (Semibold, ON) } else { (Regular, DIM) };
        let w = self.c.w as f32;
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
fn size_of(panel: &Panel, screen: (f32, f32)) -> (i32, i32) {
    match panel.tour {
        Some(MODULES | MORE) => WALL,
        Some(_) => TOUR,
        None if panel.page == LAYOUT => {
            let (w, h) = board(screen).size;
            (224 + w.max(NARROW).ceil() as i32, (126 + h.ceil() as i32).max(SETTINGS.1))
        }
        None => SETTINGS,
    }
}

pub fn view(panel: &Panel, facts: &Facts) -> (Canvas, Vec<Zone>) {
    let (w, h) = size_of(panel, facts.screen);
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
    for i in 0..(s.c.ph as f32 / crate::draw::scale() - 48.0) as i32 / 6 {
        s.c.disc(178.0, 27.0 + i as f32 * 6.0, 0.7, 0x3a3a40);
    }
    rail(s, facts);
    if s.panel.page == LAYOUT {
        return spread(s, facts);
    }
    if let Some(service) = s.panel.wait {
        s.c.text(say(GUIDES[service].title), s.left, 37.0, 16.0, Semibold, ON, 0.0, 300.0);
        return guide(s, facts, service, 58.0, 72.0);
    }
    stage(s, facts);
    let panel = s.panel;
    let page = panel.page;
    let title = if page < COUNT { name(page) } else { say(PAGES[page - COUNT]) };
    s.c.text(title, s.left, 37.0, 16.0, Semibold, ON, 0.0, 300.0);

    if page < COUNT {
        let wide = facts.settings.layout.places[page].wide;
        let right = s.right() - 28.0;
        let two = t("2 colonnes", "2 columns");
        s.button(right - (measure(two, 12.0, Semibold) + 24.0).ceil() - 6.0, 17.0, t("1 colonne", "1 column"), !wide, Action::Wide(page, false));
        s.button(right, 17.0, two, wide, Action::Wide(page, true));
        let detail = match page {
            MUSIC => t("Se cache quand rien ne joue, 5 min après une pause", "Hides when nothing plays, 5 min after a pause"),
            AGENDA => t("Se cache tant qu’aucun agenda n’est relié", "Hidden until a calendar is linked"),
            NOTIFICATIONS => t("Se cache quand il n’y a rien de nouveau", "Hides when there is nothing new"),
            AI => t("Se cache tant qu’aucune IA n’est reliée", "Hidden until an AI is linked"),
            BATTERIES => t("Se cache quand aucune batterie ne donne son niveau", "Hides when no battery gives its level"),
            _ => "",
        };
        s.switch(ROWS, t("Afficher sur le bureau", "Show on the desktop"), detail, !facts.settings.hidden[page], Action::Show(page));
        s.rule(ROWS + ROW);
    }
    let below = ROWS + ROW;
    match page {
        CLOCK => s.notes(below + 28.0, &[(t("Un point par minute. Le point orange est la minute en cours.", "One dot per minute. The orange dot is the current minute."), false)]),
        MUSIC => s.notes(below + 28.0, &[(t("Suit Spotify : titre, pochette, lecture et volume.", "Follows Spotify: title, cover, playback and volume."), false)]),
        WEATHER | AGENDA | NOTIFICATIONS | GITHUB | AI => setup(s, facts, page, below),
        POMODORO => pomodoro(s, facts, below),
        TODO => tasks(s, facts, below),
        YEAR => calendar(s, facts, below),
        PC => s.notes(below + 28.0, &[
            (t("Relevé toutes les 5 secondes, seulement si la carte est allumée.", "Read every 5 seconds, only while the card is on."), false),
            (t("Cachée derrière une fenêtre, elle ne se redessine pas.", "Behind a window, it is not redrawn."), false),
            (t("Un clic sur la carte ouvre le Gestionnaire des tâches.", "Click the card to open Task Manager."), false),
        ]),
        BATTERIES => batteries(s, facts, below),
        _ => {
            s.switch(ROWS, t("Lancer avec Windows", "Start with Windows"), "", panel.startup, Action::Startup);
            s.rule(below);
            s.label(s.left, below, 120.0, t("Langue", "Language"), "", DIM);
            languages(s, s.right(), below + 8.0);
            s.rule(below + ROW);
            version(s, facts, below + ROW);
            s.rule(below + 2.0 * ROW);
            s.label(s.left, below + 2.0 * ROW, 260.0, t("Présentation", "Introduction"), t("Choisir et régler les modules pas à pas", "Choose and set up the modules step by step"), DIM);
            s.button(s.right(), below + 2.0 * ROW + 8.0, t("Revoir", "Replay"), false, Action::Tour);
            s.rule(below + 3.0 * ROW);
            s.notes(below + 3.0 * ROW + 28.0, &[(t("Tes paramètres, tes liens d’agenda et tes clés restent sur ce PC.", "Your settings, calendar links and keys stay on this PC."), false)]);
        }
    }
}

/// Les durées du minuteur.
fn pomodoro(s: &mut Sheet, facts: &Facts, y: f32) {
    let plan = &facts.settings.plan;
    let minutes = |n: i64| format!("{n} min");
    let rows = [
        (t("Séance de travail", "Work session"), minutes(plan.work)),
        (t("Pause", "Break"), minutes(plan.short)),
        (t("Grande pause", "Long break"), minutes(plan.long)),
        (t("Séances avant la grande pause", "Sessions before the long break"), plan.rounds.to_string()),
    ];
    for (i, (title, value)) in rows.iter().enumerate() {
        s.knob(y + i as f32 * 42.0, title, value, i);
    }
    s.rule(y + 172.0);
    s.notes(y + 196.0, &[
        (t("Un clic sur la carte lance ou arrête, un clic droit permet de passer.", "Click the card to start or pause, right-click it to skip."), false),
        (t("Windows te prévient à la fin de chaque séance et de chaque pause.", "Windows tells you when each session and each break ends."), false),
        (t("La pause démarre seule, la séance suivante attend ton clic.", "Breaks start by themselves, the next session waits for you."), false),
    ]);
}

/// De quoi ajouter une tâche, puis la liste.
fn tasks(s: &mut Sheet, facts: &Facts, y: f32) {
    let list = &facts.tasks.0;
    let add = t("Ajouter", "Add");
    let left = s.button(s.right(), y + 16.0, add, !s.panel.field.text.trim().is_empty(), Action::Apply);
    s.field(y + 12.0, left - 8.0 - s.left, t("Ajoute une tâche", "Add a task"));
    let pages = list.len().div_ceil(LINES).max(1);
    let page = s.panel.sheet.min(pages - 1);
    let top = y + 58.0;
    for (i, task) in list.iter().enumerate().skip(page * LINES).take(LINES) {
        let (y, action, drop) = (top + (i - page * LINES) as f32 * LINE, Action::Task(i), Action::Drop(i));
        if s.hot(action) || s.hot(drop) {
            s.c.pill(s.left - 8.0, y, WIDE + 16.0, LINE, 8.0, 0x131315);
        }
        let hot = s.hot(action);
        check(&mut s.c, s.left + 8.0, y + LINE / 2.0, task.done.is_some(), hot);
        s.c.text(&task.text, s.left + 26.0, y + 18.5, 13.0, Regular, if task.done.is_some() { DIM } else { ON }, 0.0, WIDE - 60.0);
        for n in 0..5 {
            let d = n as f32 * 2.2;
            for from in [d, 8.8 - d] {
                s.c.disc(s.right() - 12.0 + d, y + 9.6 + from, 1.0, if s.hot(drop) { HOT } else { 0x77777f });
            }
        }
        s.zone(action, s.left - 8.0, y, WIDE - 18.0, LINE);
        s.zone(drop, s.right() - 26.0, y, 34.0, LINE);
    }
    let (below, panel) = (top + LINES as f32 * LINE + 22.0, s.panel);
    match &panel.note {
        Some((trouble, text)) => s.c.text(text, s.left, below, 11.5, Regular, if *trouble { HOT } else { DIM }, 0.0, WIDE - 90.0),
        None if list.is_empty() => s.notes(top + 18.0, &[(t("Rien à faire pour l’instant.", "Nothing to do for now."), false), (t("Ta liste reste sur ce PC, dans un simple fichier texte.", "Your list stays on this PC, in a plain text file."), false)]),
        None => s.c.text(t("Une tâche cochée disparaît le lendemain.", "A checked task goes away the next day."), s.left, below, 11.5, Regular, DIM, 0.0, WIDE - 90.0),
    }
    if pages > 1 {
        s.pager(below, page, pages);
    }
}

/// Mois affiché par le calendrier : celui qu'on a choisi, sinon celui de la date attendue, sinon le mois en cours.
pub fn month_of(panel: &Panel, settings: &Settings, today: i64) -> i64 {
    panel.month.unwrap_or_else(|| {
        let (y, m, _) = dates::date(settings.target.as_ref().map_or(today, |t| t.day.max(today)));
        y * 12 + m - 1
    })
}

/// La date attendue par la carte Année : son nom à gauche, un calendrier à droite.
fn calendar(s: &mut Sheet, facts: &Facts, y: f32) {
    let (target, today, cell) = (facts.settings.target.as_ref(), facts.today, 25.0);
    let left = s.right() - 7.0 * cell;
    s.c.text(t("Ce que tu attends", "What you look forward to"), s.left, y + 21.0, 12.0, Regular, DIM, 0.0, 180.0);
    s.field(y + 30.0, 184.0, t("Les vacances", "The holidays"));
    if let Some(target) = target {
        let clear = t("Oublier la date", "Forget the date");
        let width = (measure(clear, 12.0, Semibold) + 24.0).ceil();
        s.button(s.left + width, y + 76.0, clear, false, Action::NoDay);
        if s.panel.field.text.trim() != target.name {
            let save = t("Valider", "Save");
            let end = s.left + width + 8.0 + (measure(save, 12.0, Semibold) + 24.0).ceil();
            s.button(end, y + 76.0, save, true, Action::Apply);
        }
    }

    let shown = month_of(s.panel, facts.settings, today);
    let (year, month) = (shown.div_euclid(12), shown.rem_euclid(12) + 1);
    let first = dates::days(year, month, 1);
    let next = if month == 12 { dates::days(year + 1, 1, 1) } else { dates::days(year, month + 1, 1) };
    s.c.text(&format!("{} {year}", cards::month_name(month)), left + 7.0, y + 21.0, 13.0, Semibold, ON, 0.0, 118.0);
    s.turner(s.right() - 36.0, y + 17.0, false, first > today);
    s.turner(s.right() - 10.0, y + 17.0, true, shown < dates::date(today).0 * 12 + 120);
    for day in 0..7 {
        let name: String = cards::day_name(day).chars().take(1).collect();
        s.c.text(&name, left + (day as f32 + 0.5) * cell, y + 44.0, 11.0, Regular, 0x5a5a62, 0.5, cell);
    }
    for day in first..next {
        let at = dates::weekday(first) + day - first;
        let (x, y) = (left + (at % 7) as f32 * cell, y + 51.0 + (at / 7) as f32 * 24.0);
        let (action, chosen) = (Action::Day(day), target.is_some_and(|t| t.day == day));
        if chosen || day >= today && s.hot(action) {
            s.c.pill(x + 1.0, y, cell - 2.0, 23.0, 7.0, if chosen { HOT } else { HOVER });
        }
        let color = if chosen { INK } else if day < today { 0x4a4a51 } else { ON };
        s.c.text(&(day - first + 1).to_string(), x + cell / 2.0, y + 15.8, 12.0, if chosen || day == today { Semibold } else { Regular }, color, 0.5, cell);
        if day == today && !chosen {
            s.c.disc(x + cell / 2.0, y + 20.0, 1.4, HOT);
        }
        if day >= today {
            s.zone(action, x, y - 0.5, cell, 24.0);
        }
    }
    let (text, more) = (year::summary(today, target), t("Clique un jour du calendrier pour le choisir.", "Click a day in the calendar to choose it."));
    s.notes(y + 218.0, &[(&text, false), (more, false)]);
}

/// Les batteries que Windows sait lire, ou pourquoi il n'y en a pas.
fn batteries(s: &mut Sheet, facts: &Facts, y: f32) {
    let first = match facts.batteries.len() {
        0 => t("Aucune batterie lisible en ce moment.", "No battery can be read right now.").into(),
        1 => t("Une batterie trouvée.", "One battery found.").into(),
        n => tf!("{n} batteries trouvées.", "{n} batteries found."),
    };
    s.notes(y + 28.0, &[
        (&first, false),
        (t("Le PC portable, et les appareils Bluetooth qui donnent leur niveau.", "Your laptop, and Bluetooth devices that give their level."), false),
        (t("Avec une petite clé USB, Windows ne connaît pas le niveau.", "With a small USB receiver, Windows does not know the level."), false),
        (t("Orange à partir de 20 %. Relevé toutes les 5 minutes.", "Orange from 20% down. Read every 5 minutes."), false),
    ]);
}

/// Un bouton par langue, calés à droite sur `right`.
fn languages(s: &mut Sheet, right: f32, y: f32) {
    Lang::ALL.into_iter().rev().fold(right, |right, lang| s.button(right, y, lang.name(), lang == Lang::now(), Action::Lang(lang)) - 6.0);
}

/// La disposition : l'écran en réduction, où les cartes se glissent et choisissent leur largeur, puis le coin de toutes.
fn spread(s: &mut Sheet, facts: &Facts) {
    let (panel, settings, b) = (s.panel, facts.settings, board(facts.screen));
    let (grid, shown) = (layout::grid(facts.screen.0, facts.screen.1), shown(settings));
    let plan = panel.dropped(settings, facts.screen);
    let places = plan.arrange(shown, grid);
    let held = panel.drag.filter(|d| d.moved);
    let pick = panel.picked(settings);
    s.c.text(say(PAGES[0]), s.left, 37.0, 16.0, Semibold, ON, 0.0, 300.0);

    s.c.pill(b.x - 1.0, b.y - 1.0, b.size.0 + 2.0, b.size.1 + 2.0, 10.0, OFF);
    s.c.pill(b.x, b.y, b.size.0, b.size.1, 9.0, 0x101012);
    let side = (148.0 * b.k).round();
    let spot = |p: Place| {
        let (x, y) = plan.origin(p, b.size, b.k);
        ((b.x + x).trunc(), (b.y + y).trunc(), if p.wide { (310.0 * b.k).round() } else { side })
    };
    for (col, row) in (0..grid.1).flat_map(|row| (0..grid.0).map(move |col| (col, row))) {
        let cell = Place { col, row, wide: false };
        if !places.iter().flatten().any(|p| p.row == row && (p.col..p.col + p.span()).contains(&col)) {
            let (x, y, _) = spot(cell);
            s.c.disc(x + side / 2.0, y + side / 2.0, 1.4, 0x3a3a40);
        }
    }
    for card in 0..COUNT {
        let (Some(place), Some(image)) = (places[card], facts.all.get(card)) else { continue };
        let (x, y, w) = spot(place);
        let action = Action::Tile(card);
        if held.is_some_and(|d| d.card == card) {
            s.c.outline(x + 0.5, y + 0.5, w - 1.0, side - 1.0, 14.0 * b.k, HOT);
            continue;
        }
        s.c.paste(image, x as i32, y as i32, if facts.seen[card] { 1.0 } else { 0.45 });
        if held.is_none() && (card == pick || s.hot(action)) {
            s.c.outline(x - 0.5, y - 0.5, w + 1.0, side + 1.0, 14.0 * b.k, if card == pick { ON } else { DIM });
        }
        s.zone(action, x, y, w, side);
        // Le choix de la largeur se montre sur la carte survolée, et reste sur la dernière touchée.
        let near = |a: Option<Action>| matches!(a, Some(Action::Tile(c) | Action::Wide(c, _)) if c == card);
        if held.is_none() && (card == pick || near(panel.hover) || near(panel.focus)) {
            s.columns(x + w / 2.0, y + side - 27.0, card, place.wide);
        }
    }

    let (y, right) = (b.y + b.size.1 + 12.0, s.c.w as f32 - 24.0);
    if shown.contains(&true) {
        s.c.text(t("Fais glisser une carte pour la déplacer.", "Drag a card to move it."), s.left, y + 18.5, 12.0, Regular, DIM, 0.0, right - s.left - 285.0);
        s.c.text(t("Passe la souris dessus pour choisir une ou deux colonnes.", "Hover over it to choose one or two columns."), s.left, y + 40.0, 12.0, Regular, DIM, 0.0, right - s.left);
    } else {
        s.notes(y + 18.5, &[(t("Aucun module n’est allumé.", "No module is turned on."), false)]);
    }
    s.c.text(t("Coin de l’écran", "Screen corner"), right - 180.0, y + 18.5, 12.0, Regular, DIM, 1.0, 120.0);
    for (i, (left, bottom)) in [(true, false), (false, false), (true, true), (false, true)].into_iter().enumerate() {
        let (x, action) = (right - 170.0 + i as f32 * 44.0, Action::Corner(left, bottom));
        let active = (settings.layout.left, settings.layout.bottom) == (left, bottom);
        s.c.pill(x, y, 38.0, 28.0, 8.0, if active { ON } else if s.hot(action) { HOVER } else { RAISED });
        for dot in 0..7 * 5 {
            let (col, row) = (dot % 7, dot / 7);
            let here = (if left { col < 3 } else { col > 3 }) && (if bottom { row > 2 } else { row < 2 });
            let (r, color) = if here { (1.7, if active { HOT } else { ON }) } else { (0.8, if active { 0x77777f } else { 0x5a5a62 }) };
            s.c.disc(x + 7.0 + col as f32 * 4.0, y + 6.0 + row as f32 * 4.0, r, color);
        }
        s.zone(action, x - 2.0, y - 2.0, 42.0, 32.0);
    }
    if settings.layout != Layout::default() {
        s.button(right - 28.0, 17.0, t("Disposition d’origine", "Reset layout"), false, Action::Reset);
    }

    if let Some((drag, image)) = held.and_then(|d| Some((d, facts.all.get(d.card)?))) {
        s.c.paste(image, drag.at.0 as i32, drag.at.1 as i32, 1.0);
        s.c.outline(drag.at.0.trunc() - 0.5, drag.at.1.trunc() - 0.5, image.w as f32 + 1.0, side + 1.0, 14.0 * b.k, ON);
    }
}

/// Réglages propres à une carte, à partir de la hauteur `y`.
fn setup(s: &mut Sheet, facts: &Facts, card: usize, y: f32) {
    match card {
        WEATHER => weather(s, facts, y),
        AGENDA => agenda(s, facts, y),
        GITHUB => github(s, facts, y),
        AI => ais(s, facts, y),
        _ if facts.failed[NOTIFICATIONS] => {
            s.label(s.left, y, 260.0, t("Lecture bloquée", "Access blocked"), t("Windows refuse l’accès aux notifications", "Windows denies access to notifications"), HOT);
            s.button(s.right(), y + 8.0, t("Autoriser", "Allow"), true, Action::Access);
        }
        _ => apps(s, facts, y + 8.0),
    }
}

/// Les applications qui envoient des notifications sur ce PC, chacune avec son interrupteur.
fn apps(s: &mut Sheet, facts: &Facts, y: f32) {
    let Some(apps) = facts.apps else { return s.notes(y + 20.0, &[(t("Lecture des applications…", "Reading the apps…"), false)]) };
    if apps.is_empty() {
        return s.notes(y + 20.0, &[(t("Aucune application n’a encore envoyé de notification.", "No app has sent a notification yet."), false), (t("Elles s’ajouteront ici toutes seules.", "They will be added here automatically."), false)]);
    }
    let pages = apps.len().div_ceil(CHIPS);
    let page = s.panel.sheet.min(pages - 1);
    let w = (WIDE - 8.0) / 2.0;
    for (i, app) in apps.iter().enumerate().skip(page * CHIPS).take(CHIPS) {
        let cell = i - page * CHIPS;
        s.chip(s.left + (cell % 2) as f32 * (w + 8.0), y + (cell / 2) as f32 * PITCH, w, app, !app.blocked && !facts.settings.muted.contains(&app.name), Action::App(i));
    }
    let rows = if pages > 1 { CHIPS / 2 } else { apps.len().div_ceil(2) };
    let below = y + rows as f32 * PITCH + 12.0;
    s.c.text(t("Les nouvelles s’ajoutent ici toutes seules.", "New ones are added here automatically."), s.left, below, 11.5, Regular, DIM, 0.0, WIDE - 90.0);
    if pages > 1 {
        s.pager(below, page, pages);
    }
}

fn version(s: &mut Sheet, facts: &Facts, y: f32) {
    let ready = |v: &str| tf!("La version {v} est disponible", "Version {v} is available");
    let (detail, color) = match facts.version {
        Version::Unknown => (t("Recherche automatique toutes les 2 heures", "Checks automatically every 2 hours").into(), DIM),
        Version::Checking => (t("Recherche…", "Checking…").into(), DIM),
        Version::Current => (t("C’est la dernière version", "This is the latest version").into(), DIM),
        Version::Ready(v) => (ready(v), HOT),
        Version::Loading(v) => (tf!("Téléchargement de la version {v}…", "Downloading version {v}…"), DIM),
        Version::Broken(why) => ((*why).into(), HOT),
    };
    s.label(s.left, y, 230.0, &format!("Version {VERSION}"), &detail, color);
    match facts.version {
        Version::Ready(_) => {
            let left = s.button(s.right(), y + 8.0, t("Installer", "Install"), true, Action::Install);
            s.button(left - 8.0, y + 8.0, t("Nouveautés", "What’s new"), false, Action::News);
        }
        Version::Checking | Version::Loading(_) => {}
        _ => _ = s.button(s.right(), y + 8.0, t("Rechercher", "Check now"), false, Action::Check),
    }
}

/// Ligne de la colonne de gauche, avec son point.
fn entry(s: &mut Sheet, y: f32, title: &str, dot: Option<(f32, u32)>, open: bool, action: Action) {
    let hot = s.hot(action);
    if open || hot {
        s.c.pill(12.0, y, 154.0, 28.0, 8.0, if open { RAISED } else { 0x131315 });
    }
    if let Some((r, color)) = dot {
        s.c.disc(29.0, y + 14.0, r, color);
    }
    s.c.text(title, 44.0, y + 18.5, 13.0, Regular, if open || hot { ON } else { DIM }, 0.0, 116.0);
    s.zone(action, 12.0, y, 154.0, 28.0);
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
            // La première étape n'a pas de retour : sa place sert à choisir la langue.
            for (i, lang) in Lang::ALL.into_iter().enumerate() {
                let (x, action) = (18.0 + i as f32 * 36.0, Action::Lang(lang));
                let on = lang == Lang::now();
                if on || s.hot(action) {
                    s.c.pill(x, 20.0, 34.0, 24.0, 8.0, if on { RAISED } else { 0x131315 });
                }
                s.c.text(["FR", "EN"][i], x + 17.0, 36.0, 11.5, Semibold, if on || s.hot(action) { ON } else { DIM }, 0.5, 34.0);
                s.zone(action, x, 18.0, 34.0, 28.0);
            }
            s.center(378.0, 26.0, true, t("Bienvenue", "Welcome"));
            s.center(410.0, 13.0, false, t("L’heure, la météo, ton agenda, ta musique :", "The time, the weather, your calendar, your music:"));
            s.center(430.0, 13.0, false, t("de petits widgets qui se font oublier sur ton bureau.", "small widgets that stay out of your way."));
        }
        Step::Modules => {
            s.center(77.0, 20.0, true, t("Choisis tes modules", "Choose your modules"));
            let (text, color) = match !s.panel.gh && !facts.settings.hidden[GITHUB] {
                true => (t("GitHub a besoin de l’outil gh, absent de ce PC.", "GitHub needs the gh tool, which is not on this PC."), HOT),
                false => (t("Voici les cartes en taille réelle. Celles qui attendent tes informations montrent un exemple.", "These are the real cards, at full size. Those waiting for your information show an example."), DIM),
            };
            s.c.text(text, middle, 98.0, 12.0, Regular, color, 0.5, 796.0);
            // Cinq colonnes de cartes carrées ; une carte large en occupe deux.
            for (card, column, row) in [(MUSIC, 0, 0), (CLOCK, 2, 0), (WEATHER, 3, 0), (GITHUB, 4, 0), (AGENDA, 0, 1), (NOTIFICATIONS, 2, 1), (AI, 4, 1)] {
                if let Some(image) = facts.all.get(card) {
                    s.module(32.0 + column as f32 * 162.0, 112.0 + row as f32 * 184.0, card, image, !facts.settings.hidden[card]);
                }
            }
        }
        Step::More => {
            s.center(77.0, 20.0, true, t("Et si tu veux, en plus", "And a few more, if you like"));
            s.c.text(t("Éteints au départ. Tu pourras aussi les allumer plus tard, dans les paramètres.", "Off to start with. You can also turn them on later, in the settings."), middle, 98.0, 12.0, Regular, DIM, 0.5, 796.0);
            for (card, column, row) in [(POMODORO, 0, 0), (TODO, 1, 0), (PC, 3, 0), (YEAR, 0, 1), (BATTERIES, 2, 1)] {
                if let Some(image) = facts.all.get(card) {
                    s.module(113.0 + column as f32 * 162.0, 112.0 + row as f32 * 184.0, card, image, !facts.settings.hidden[card]);
                }
            }
        }
        Step::Setup(_) if s.panel.wait.is_some() => {
            let service = s.panel.wait.unwrap_or_default();
            s.center(80.0, 20.0, true, say(GUIDES[service].title));
            guide(s, facts, service, 98.0, 66.0);
        }
        Step::Setup(card) => {
            dots(&mut s.c, 60.0, 22, |x, y| 0.75 * glow(x, y, middle, 144.0, facts.card.as_ref().map_or(150.0, |c| c.w as f32 * 0.5 + 100.0)));
            if let Some(image) = &facts.card {
                s.c.paste(image, middle as i32 - image.w / 2, 70, 1.0);
            }
            let title = match *card {
                WEATHER => t("Où es-tu ?", "Where are you?"),
                AGENDA => t("Relie tes agendas", "Link your calendars"),
                NOTIFICATIONS => t("Qui peut te prévenir ?", "Who can notify you?"),
                AI => t("Quelles IA utilises-tu ?", "Which AIs do you use?"),
                _ => t("Relie ton GitHub", "Link your GitHub"),
            };
            s.center(262.0, 20.0, true, title);
            setup(s, facts, *card, 276.0);
        }
        Step::Done => {
            desktop(s, facts);
            s.center(330.0, 26.0, true, t("C’est prêt", "All set"));
            s.center(360.0, 13.0, false, t("Le point orange est l’icône de Luciole, près de l’horloge,", "The orange dot is Luciole’s icon, near the clock,"));
            s.center(380.0, 13.0, false, t("parfois derrière la flèche ^. Clique dessus pour tout régler.", "sometimes behind the ^ arrow. Click it to change anything."));
            s.rule(408.0);
            s.switch(409.0, t("Lancer avec Windows", "Start with Windows"), "", s.panel.startup, Action::Startup);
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
        s.arrow(27.0, 32.0, false, color);
        s.zone(Action::Back, 12.0, 16.0, 32.0, 32.0);
    }
    // Une étape pas encore remplie se passe d'un bouton discret, qui laisse la vedette au réglage.
    let (title, strong) = match step {
        Step::Welcome => (t("Commencer", "Get started"), true),
        Step::Done => (t("Terminer", "Finish"), true),
        Step::Setup(WEATHER) if facts.settings.city.is_none() => (t("Plus tard", "Later"), false),
        Step::Setup(AGENDA) if facts.linked == [false; 2] => (t("Plus tard", "Later"), false),
        Step::Setup(GITHUB) if !s.panel.gh => (t("Plus tard", "Later"), false),
        Step::Setup(AI) if shown_ais(facts.ais, &facts.settings.asleep).is_empty() => (t("Plus tard", "Later"), false),
        _ => (t("Suivant", "Next"), true),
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
    // Huit colonnes et cinq rangées de cases, de quatre points chacune.
    let layout = &facts.settings.layout;
    let places = layout.arrange(std::array::from_fn(|card| !facts.settings.hidden[card] && match card {
        AGENDA => facts.linked != [false; 2],
        AI => !shown_ais(facts.ais, &facts.settings.asleep).is_empty(),
        BATTERIES => !facts.batteries.is_empty(),
        _ => true,
    }), (8, 5));
    let (left, top, step) = (92.0, 74.0, 8.0);
    let lit = |col: i32, row: i32| {
        places.iter().flatten().any(|p| {
            let x = if layout.left { 1 + p.col * 4 } else { 33 - (p.col + p.span()) * 4 };
            let y = if layout.bottom { 17 - p.row * 4 } else { 1 + p.row * 4 };
            (x..x + p.span() * 4 - 1).contains(&col) && (y..y + 3).contains(&row)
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

/// Colonne de gauche : les modules, puis l'application. Le point dit si la carte est affichée, ou en orange si elle a besoin d'aide.
fn rail(s: &mut Sheet, facts: &Facts) {
    const TOP: f32 = 80.0;
    const STEP: f32 = 29.0;
    let below = TOP + COUNT as f32 * STEP + 34.0;
    s.c.text("Modules", 25.0, TOP - 10.0, 11.0, Semibold, 0x77777f, 0.0, 130.0);
    s.c.text("Application", 25.0, below - 10.0, 11.0, Semibold, 0x77777f, 0.0, 130.0);
    for card in 0..COUNT {
        let dot = match facts.settings.hidden[card] {
            _ if facts.trouble(card) => (2.6, HOT),
            false => (2.6, ON),
            true => (1.8, 0x4a4a51),
        };
        entry(s, TOP + card as f32 * STEP, name(card), Some(dot), s.panel.page == card, Action::Page(card));
    }
    // Une nouvelle version s'installe depuis « Général » : son point orange y mène.
    let update = matches!(facts.version, Version::Ready(_));
    for (i, title) in PAGES.into_iter().enumerate() {
        let page = COUNT + i;
        entry(s, below + i as f32 * STEP, say(title), (update && page == GENERAL).then_some((2.6, HOT)), s.panel.page == page, Action::Page(page));
    }
    let bottom = s.c.ph as f32 / crate::draw::scale() - 20.0;
    s.c.text(&format!("Version {VERSION}"), 25.0, bottom, 11.0, Regular, if update { HOT } else { 0x77777f }, 0.0, 130.0);
}

/// Aperçu : la vraie carte sur un bout de bureau, estompée si elle est cachée.
fn stage(s: &mut Sheet, facts: &Facts) {
    s.c.pill(s.left, 56.0, WIDE, 172.0, 10.0, 0x141416);
    for i in 0..46 * 20 {
        s.c.disc(208.0 + (i % 46) as f32 * 8.0, 66.0 + (i / 46) as f32 * 8.0, 0.8, 0x2b2b30);
    }
    match &facts.card {
        Some(card) => s.c.paste(card, s.left as i32 + (WIDE as i32 - card.w) / 2, 68, if facts.settings.hidden[s.panel.page] { 0.45 } else { 1.0 }),
        None => mark(&mut s.c, 354.0, 108.0, 34.0, 11.0),
    }
}

fn weather(s: &mut Sheet, facts: &Facts, y: f32) {
    s.c.text(t("Ville", "City"), s.left, y + 21.0, 12.0, Regular, DIM, 0.0, 200.0);
    s.field(y + 30.0, WIDE, t("Cherche une ville", "Search for a city"));
    let region = facts.settings.city.as_ref().map_or(t("Écris les premières lettres, puis choisis dans la liste.", "Type the first letters, then pick from the list."), |c| &c.region);
    let (below, list_top) = (y + 88.0, y + 70.0);
    match &s.panel.search {
        Search::Idle if facts.trouble(WEATHER) => s.notes(below, &[(t("Pas de réponse d’Open-Meteo. Nouvel essai automatique.", "No response from Open-Meteo. Retrying automatically."), true)]),
        Search::Idle => s.notes(below, &[(region, false), (t("Prévisions d’Open-Meteo, relues toutes les 30 minutes.", "Forecast from Open-Meteo, updated every 30 minutes."), false)]),
        Search::Waiting => s.notes(below, &[(t("Recherche…", "Searching…"), false)]),
        Search::Failed => s.notes(below, &[(t("Pas de réponse. Vérifie ta connexion à Internet.", "No response. Check your internet connection."), true)]),
        Search::Found(list) if list.is_empty() => s.notes(below, &[(t("Aucune ville trouvée. Écris au moins trois lettres.", "No city found. Type at least three letters."), false)]),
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
            _ if refused => t("Lien refusé", "Link refused"),
            _ if linked => t("Relié", "Linked"),
            _ => t("Pas relié", "Not linked"),
        };
        s.label(s.left, y, 120.0, service, state, if refused { HOT } else { DIM });
        let title = if linked && !refused { t("Remplacer", "Replace") } else { t("Relier", "Link") };
        let left = s.button(s.right(), y + 8.0, title, !linked || refused, Action::Link(i));
        if linked {
            let sure = s.panel.confirm == Some(i);
            s.button(left - 8.0, y + 8.0, if sure { t("Confirmer le retrait", "Confirm removal") } else { t("Retirer", "Remove") }, false, Action::Remove(i));
        }
        s.rule(y + 47.0);
    }
    let below = top + 126.0;
    match &s.panel.note {
        Some((trouble, text)) => {
            let (first, second) = crate::draw::wrap(text, 11.5, Regular, WIDE);
            s.notes(below, &[(first, *trouble), (second, *trouble)]);
        }
        None if (0..2).any(|i| facts.refused(i)) => s.notes(below, &[(t("Ce lien ne marche pas, ou ne marche plus.", "This link does not work, or no longer works."), true), (t("« Relier » te montre comment en copier un nouveau.", "“Link” shows you how to copy a new one."), false)]),
        None if facts.linked == [false; 2] => s.notes(below, &[(t("« Relier » te montre pas à pas où copier le lien de ton agenda.", "“Link” shows you step by step where to copy your calendar’s link."), false), (t("La carte apparaît sur ton bureau dès qu’un agenda est relié.", "The card appears on your desktop once a calendar is linked."), false)]),
        None => s.notes(below, &[(t("Agendas relus toutes les 15 minutes.", "Calendars are read every 15 minutes."), false), (t("Un rendez-vous présent dans les deux n’apparaît qu’une fois.", "An event found in both shows up only once."), false)]),
    }
}

/// Rectangle allumé d'un dessin du guide : colonne, ligne, largeur, hauteur, couleur.
type Lit = (i32, i32, i32, i32, u32);

/// Comment relier un agenda ou une IA. Chaque étape a un titre, une explication et un dessin, où l'orange montre où cliquer.
struct Guide {
    title: Both,
    steps: &'static [(Both, Both, &'static [Lit])],
    /// Boutons de droite à gauche, avec la page que chacun ouvre.
    sites: &'static [(Both, &'static str)],
    /// Quand l'étape décrite n'existe pas à l'écran, ou ce que Luciole fait de cet accès.
    blocked: Both,
}

const GREY: u32 = 0x5a5a62;

/// Une flèche vers un plateau : télécharger.
const DOWNLOAD: &[Lit] = &[(10, 0, 2, 5, HOT), (7, 4, 8, 1, HOT), (8, 5, 6, 1, HOT), (9, 6, 4, 1, HOT), (10, 7, 2, 1, HOT), (4, 8, 1, 3, GREY), (17, 8, 1, 3, GREY), (4, 10, 14, 1, GREY)];
/// Un terminal, avec une commande tapée.
const TERMINAL: &[Lit] = &[(1, 0, 20, 1, GREY), (2, 3, 1, 1, ON), (3, 4, 1, 1, ON), (2, 5, 1, 1, ON), (6, 4, 6, 1, HOT), (13, 4, 4, 1, HOT), (2, 8, 11, 1, GREY)];
/// Une coche.
const DONE: &[Lit] = &[(6, 5, 1, 2, ON), (7, 6, 1, 2, ON), (8, 7, 1, 2, ON), (9, 8, 1, 2, ON), (10, 7, 1, 2, ON), (11, 6, 1, 2, ON), (12, 5, 1, 2, ON), (13, 4, 1, 2, ON), (14, 3, 1, 2, ON), (15, 2, 1, 2, ON)];
/// Une page web, avec un bouton en haut à droite.
const PAGE: &[Lit] = &[(1, 1, 7, 1, ON), (15, 1, 6, 2, HOT), (1, 5, 20, 1, GREY), (1, 7, 20, 1, GREY), (1, 9, 20, 1, GREY)];
/// Une clé.
const KEY: &[Lit] = &[(3, 3, 4, 1, HOT), (2, 4, 1, 4, HOT), (7, 4, 1, 1, HOT), (7, 7, 1, 1, HOT), (3, 8, 4, 1, HOT), (7, 5, 12, 2, HOT), (14, 7, 1, 2, HOT), (17, 7, 1, 2, HOT)];
/// Une fenêtre où s'affiche la clé, à copier.
const COPY: &[Lit] = &[(2, 0, 18, 1, GREY), (2, 11, 18, 1, GREY), (2, 0, 1, 12, GREY), (19, 0, 1, 12, GREY), (5, 3, 6, 1, ON), (5, 6, 12, 2, HOT)];

const AFTER_TOOL: (Both, Both, &[Lit]) = (("Reviens ici", "Come back here"), ("Luciole reconnaît l’outil toute seule et lit seulement ton usage.", "Luciole finds the tool by itself and only reads your usage."), DONE);
const TOOL_SAFE: Both = ("Luciole demande ton usage à cet outil. Elle ne voit ni ton mot de passe, ni tes conversations.", "Luciole asks this tool for your usage. It never sees your password or your conversations.");
const ADMIN_SAFE: Both = ("Cette clé permet aussi de gérer l’organisation. Luciole la garde chiffrée sur ce PC et ne lit que la dépense du mois.", "This key can also manage the organization. Luciole keeps it encrypted on this PC and only reads this month’s spending.");
const KEY_SAFE: Both = ("Cette clé permet aussi d’utiliser ton crédit. Luciole la garde chiffrée sur ce PC et ne lit que ton solde.", "This key can also spend your credit. Luciole keeps it encrypted on this PC and only reads your balance.");

/// Les agendas, dans l'ordre de `SERVICES`, puis les IA, dans l'ordre de `usage::SOURCES`.
/// Les noms entre guillemets sont ceux des pages des services.
const GUIDES: [Guide; SERVICES.len() + SOURCES.len()] = [
    Guide {
        title: ("Relier Google Agenda", "Link Google Calendar"),
        steps: &[
            (("Ouvre les paramètres", "Open the settings"), ("Le bouton « Ouvrir Google Agenda », plus bas, t’y emmène.", "The “Open Google Calendar” button below takes you there."), &[(9, 2, 6, 1, HOT), (14, 2, 1, 6, HOT), (13, 3, 1, 1, HOT), (12, 4, 1, 1, HOT), (11, 5, 1, 1, HOT), (10, 6, 1, 1, HOT), (9, 7, 1, 1, HOT), (8, 8, 1, 1, HOT), (7, 9, 1, 1, HOT)]),
            (("Choisis ton agenda", "Pick your calendar"), ("Clique sur son nom, à gauche, sous « Paramètres de mes agendas ».", "Click its name on the left, under “Settings for my calendars”."), &[(1, 1, 8, 1, GREY), (1, 4, 6, 2, HOT), (1, 8, 5, 1, GREY), (1, 10, 7, 1, GREY), (12, 1, 6, 1, GREY), (12, 4, 9, 1, GREY), (12, 6, 9, 1, GREY), (12, 8, 5, 1, GREY)]),
            (("Va à « Intégrer l’agenda »", "Go to “Integrate calendar”"), ("Dans le menu qui s’ouvre sous son nom.", "In the menu that opens under its name."), &[(1, 1, 6, 1, ON), (3, 3, 5, 1, GREY), (3, 5, 6, 1, GREY), (3, 7, 7, 2, HOT), (3, 10, 4, 1, GREY), (13, 1, 6, 1, GREY), (13, 4, 8, 1, GREY), (13, 6, 8, 1, GREY), (13, 8, 5, 1, GREY)]),
            (("Copie l’adresse secrète", "Copy the secret address"), ("« Adresse secrète au format iCal », en dernier. Pas l’adresse publique.", "“Secret address in iCal format”, the last one. Not the public address."), &[(1, 1, 5, 1, GREY), (1, 3, 5, 1, GREY), (1, 5, 5, 1, GREY), (9, 1, 7, 1, GREY), (9, 3, 12, 1, GREY), (9, 5, 12, 1, GREY), (9, 8, 6, 1, ON), (9, 10, 12, 2, HOT)]),
        ],
        sites: &[(("Ouvrir Google Agenda", "Open Google Calendar"), "https://calendar.google.com/calendar/r/settings")],
        blocked: ("Pas d’adresse secrète ? Avec un compte professionnel ou scolaire, le partage est peut-être bloqué : vois avec l’administrateur.", "No secret address? With a work or school account, sharing may be blocked: ask the administrator."),
    },
    Guide {
        title: ("Relier Outlook", "Link Outlook"),
        steps: &[
            (("Ouvre les paramètres", "Open the settings"), ("Ouvre ton Outlook avec un bouton plus bas, puis clique sur la roue dentée.", "Open your Outlook with a button below, then click the gear."), &[(1, 1, 5, 1, GREY), (8, 1, 7, 1, GREY), (18, 1, 3, 1, HOT), (19, 0, 1, 3, HOT), (1, 4, 20, 1, GREY), (1, 7, 20, 1, GREY), (1, 10, 20, 1, GREY)]),
            (("Va à « Calendriers partagés »", "Go to “Shared calendars”"), ("Dans la partie « Calendrier » des paramètres.", "In the “Calendar” part of the settings."), &[(1, 1, 4, 1, GREY), (1, 3, 5, 1, ON), (1, 5, 3, 1, GREY), (8, 1, 5, 1, GREY), (8, 3, 4, 1, GREY), (8, 5, 6, 2, HOT), (8, 8, 5, 1, GREY), (16, 1, 5, 1, GREY), (16, 3, 5, 1, GREY)]),
            (("Publie ton calendrier", "Publish your calendar"), ("Sous « Publier un calendrier » : choisis-le, avec tous les détails, puis « Publier ».", "Under “Publish a calendar”: pick it, with all details, then “Publish”."), &[(1, 1, 9, 1, ON), (1, 4, 9, 2, GREY), (12, 4, 9, 2, GREY), (1, 8, 6, 2, HOT)]),
            (("Copie le lien ICS", "Copy the ICS link"), ("Il apparaît au même endroit une fois le calendrier publié.", "It shows up in the same place once the calendar is published."), &[(1, 1, 9, 1, ON), (1, 4, 3, 1, GREY), (6, 4, 15, 1, GREY), (1, 7, 3, 1, ON), (6, 7, 15, 2, HOT)]),
        ],
        sites: &[(("Compte pro", "Work account"), Event::OUTLOOK_WORK), (("Compte perso", "Personal account"), Event::OUTLOOK_HOME)],
        blocked: ("Impossible de publier, ou pas de choix avec les détails ? Ton entreprise le bloque : vois avec l’administrateur.", "Can’t publish, or no option with details? Your company blocks it: ask the administrator."),
    },
    Guide {
        title: ("Relier Claude", "Link Claude"),
        steps: &[
            (("Installe Claude Code", "Install Claude Code"), ("C’est l’outil officiel d’Anthropic. Le bouton plus bas ouvre sa page.", "It is Anthropic’s official tool. The button below opens its page."), DOWNLOAD),
            (("Connecte ton compte", "Sign in to your account"), ("Dans un terminal, écris « claude », puis suis ce qui s’affiche.", "In a terminal, type “claude”, then follow what it says."), TERMINAL),
            AFTER_TOOL,
        ],
        sites: &[(("Installer Claude Code", "Get Claude Code"), "https://claude.com/product/claude-code")],
        blocked: TOOL_SAFE,
    },
    Guide {
        title: ("Relier ChatGPT", "Link ChatGPT"),
        steps: &[
            (("Installe Codex", "Install Codex"), ("C’est l’outil officiel d’OpenAI. Le bouton plus bas ouvre sa page.", "It is OpenAI’s official tool. The button below opens its page."), DOWNLOAD),
            (("Connecte ton compte ChatGPT", "Sign in to ChatGPT"), ("Dans un terminal, écris « codex login ».", "In a terminal, type “codex login”."), TERMINAL),
            AFTER_TOOL,
        ],
        sites: &[(("Installer Codex", "Get Codex"), "https://developers.openai.com/codex/cli")],
        blocked: TOOL_SAFE,
    },
    Guide {
        title: ("Relier Copilot", "Link Copilot"),
        steps: &[
            (("Installe l’outil gh", "Install the gh tool"), ("C’est l’outil officiel de GitHub. Le bouton plus bas ouvre sa page.", "It is GitHub’s official tool. The button below opens its page."), DOWNLOAD),
            (("Connecte ton compte GitHub", "Sign in to GitHub"), ("Dans un terminal, écris « gh auth login ».", "In a terminal, type “gh auth login”."), TERMINAL),
            AFTER_TOOL,
        ],
        sites: &[(("Installer gh", "Get gh"), "https://cli.github.com/")],
        blocked: TOOL_SAFE,
    },
    Guide {
        title: ("Relier Gemini", "Link Gemini"),
        steps: &[
            (("Installe Antigravity CLI", "Install Antigravity CLI"), ("C’est l’outil officiel de Google. Le bouton plus bas ouvre sa page.", "It is Google’s official tool. The button below opens its page."), DOWNLOAD),
            (("Connecte ton compte Google", "Sign in to Google"), ("Dans un terminal, écris « agy login ».", "In a terminal, type “agy login”."), TERMINAL),
            AFTER_TOOL,
        ],
        sites: &[(("Installer Antigravity", "Get Antigravity"), "https://antigravity.google/docs/cli/install")],
        blocked: TOOL_SAFE,
    },
    Guide {
        title: ("Relier l’API OpenAI", "Link the OpenAI API"),
        steps: &[
            (("Ouvre la page des clés admin", "Open the admin keys page"), ("Il faut être propriétaire de l’organisation.", "You must be an owner of the organization."), PAGE),
            (("Crée une clé admin", "Create an admin key"), ("« Create new admin key ». Une clé ordinaire ne donne pas les dépenses.", "“Create new admin key”. A regular key does not show spending."), KEY),
            (("Copie-la", "Copy it"), ("Elle commence par « sk-admin- » et ne s’affiche qu’une fois.", "It starts with “sk-admin-” and is shown only once."), COPY),
        ],
        sites: &[(("Ouvrir les clés OpenAI", "Open OpenAI keys"), "https://platform.openai.com/settings/organization/admin-keys")],
        blocked: ADMIN_SAFE,
    },
    Guide {
        title: ("Relier l’API Anthropic", "Link the Anthropic API"),
        steps: &[
            (("Ouvre la page des clés admin", "Open the admin keys page"), ("Avec un compte individuel, crée d’abord une organisation.", "With an individual account, create an organization first."), PAGE),
            (("Crée une clé admin", "Create an admin key"), ("Une clé ordinaire ne donne pas les dépenses.", "A regular key does not show spending."), KEY),
            (("Copie-la", "Copy it"), ("Elle commence par « sk-ant-admin » et ne s’affiche qu’une fois.", "It starts with “sk-ant-admin” and is shown only once."), COPY),
        ],
        sites: &[(("Ouvrir les clés Anthropic", "Open Anthropic keys"), "https://platform.claude.com/keys/admin-keys")],
        blocked: ADMIN_SAFE,
    },
    Guide {
        title: ("Relier OpenRouter", "Link OpenRouter"),
        steps: &[
            (("Ouvre la page des clés", "Open the keys page"), ("Le bouton plus bas t’y emmène.", "The button below takes you there."), PAGE),
            (("Crée une clé", "Create a key"), ("Avec un plafond, la carte suit ce plafond. Sinon, elle montre ton solde.", "With a limit, the card follows that limit. Otherwise it shows your balance."), KEY),
            (("Copie-la", "Copy it"), ("Elle commence par « sk-or- » et ne s’affiche qu’une fois.", "It starts with “sk-or-” and is shown only once."), COPY),
        ],
        sites: &[(("Ouvrir les clés OpenRouter", "Open OpenRouter keys"), "https://openrouter.ai/keys")],
        blocked: KEY_SAFE,
    },
    Guide {
        title: ("Relier DeepSeek", "Link DeepSeek"),
        steps: &[
            (("Ouvre la page des clés", "Open the keys page"), ("Le bouton plus bas t’y emmène.", "The button below takes you there."), PAGE),
            (("Crée une clé", "Create a key"), ("La carte montrera le solde de ton compte.", "The card will show your account balance."), KEY),
            (("Copie-la", "Copy it"), ("Elle commence par « sk- » et ne s’affiche qu’une fois.", "It starts with “sk-” and is shown only once."), COPY),
        ],
        sites: &[(("Ouvrir les clés DeepSeek", "Open DeepSeek keys"), "https://platform.deepseek.com/api_keys")],
        blocked: KEY_SAFE,
    },
];

/// Rang du guide d'une IA, et l'inverse ; les premiers sont ceux des agendas.
pub fn guide_of(source: usize) -> usize {
    SERVICES.len() + source
}

pub fn source_of(guide: usize) -> Option<usize> {
    guide.checked_sub(SERVICES.len())
}

/// Page ouverte par un bouton du guide.
pub fn site(service: usize, i: usize) -> &'static str {
    GUIDES[service].sites[i].1
}

/// Place laissée au texte d'une étape, entre son numéro et son dessin.
const TEXT: f32 = WIDE - 30.0 - 112.0;

/// Un guide, affiché en attendant un lien, une clé ou un outil : ses étapes espacées de `pitch`, à partir de `top`.
fn guide(s: &mut Sheet, facts: &Facts, service: usize, top: f32, pitch: f32) {
    let Guide { steps, sites, blocked, .. } = &GUIDES[service];
    let blocked = say(*blocked);
    for (i, (title, detail, shape)) in steps.iter().map(|s| (say(s.0), say(s.1), s.2)).enumerate() {
        let (x, y) = (s.left + 30.0, top + i as f32 * pitch);
        s.c.digits(&(i + 1).to_string(), s.left as i32, y as i32 + 6, 3, 2, ON);
        s.c.text(title, x, y + 16.0, 13.0, Semibold, ON, 0.0, TEXT);
        let (first, second) = crate::draw::wrap(detail, 11.5, Regular, TEXT);
        s.c.text(first, x, y + 34.0, 11.5, Regular, DIM, 0.0, TEXT);
        s.c.text(second, x, y + 50.0, 11.5, Regular, DIM, 0.0, TEXT);
        let left = s.right() - 100.0;
        s.c.pill(left, y, 100.0, 58.0, 8.0, 0x141416);
        for dot in 0..22 * 12 {
            let (col, row) = (dot % 22, dot / 22);
            let lit = shape.iter().find(|(x, y, w, h, _)| (*x..x + w).contains(&col) && (*y..y + h).contains(&row));
            let (r, color) = lit.map_or((0.6, 0x2b2b30), |l| (1.6, l.4));
            s.c.disc(left + 8.0 + col as f32 * 4.0, y + 7.0 + row as f32 * 4.0, r, color);
        }
    }

    let y = top + steps.len() as f32 * pitch + 6.0;
    let mut right = s.right();
    for (i, (name, _)) in sites.iter().enumerate() {
        right = s.button(right, y, say(*name), true, Action::Visit(i)) - 8.0;
    }
    s.button(right, y, t("Annuler", "Cancel"), false, Action::Link(service));

    let (trouble, state) = match &s.panel.note {
        Some((trouble, text)) => (*trouble, text.as_str()),
        None => match source_of(service).map(|i| SOURCES[i].access) {
            None => (false, t("En attente du lien. Copie-le, Luciole s’occupe du reste.", "Waiting for the link. Copy it, Luciole does the rest.")),
            Some(Access::Key) => (false, t("En attente de la clé. Copie-la, Luciole s’occupe du reste.", "Waiting for the key. Copy it, Luciole does the rest.")),
            Some(Access::Tool(..)) => (false, t("En attente. Luciole vérifie quand tu reviens sur cette fenêtre.", "Waiting. Luciole checks when you come back to this window.")),
        },
    };
    s.c.disc(s.left + 3.0, y + 48.0, 3.0, HOT);
    s.c.text(state, s.left + 14.0, y + 52.0, 12.0, Regular, if trouble { HOT } else { ON }, 0.0, WIDE - 14.0);
    let (first, second) = crate::draw::wrap(blocked, 11.5, Regular, WIDE);
    s.notes(y + 74.0, &[(first, false), (second, false)]);
    // Une clé refusée peut se remplacer, ou s'effacer.
    if let Some(source) = source_of(service).filter(|i| SOURCES[*i].access == Access::Key && facts.ais[*i].failure != Some(Failure::Missing)) {
        s.rule(y + 108.0);
        s.label(s.left, y + 108.0, 230.0, t("Une clé est déjà enregistrée", "A key is already saved"), t("La nouvelle la remplacera", "The new one will replace it"), DIM);
        s.button(s.right(), y + 116.0, t("Oublier la clé", "Forget the key"), false, Action::Forget(source));
    }
}

/// Les IA : les abonnements à gauche, les API à droite. Un clic en montre ou en cache une, ou ouvre son guide.
fn ais(s: &mut Sheet, facts: &Facts, y: f32) {
    let w = (WIDE - 8.0) / 2.0;
    for (x, title) in [(s.left, t("Abonnements", "Subscriptions")), (s.left + w + 8.0, t("API, avec une clé", "API, with a key"))] {
        s.c.text(title, x, y + 17.0, 11.0, Semibold, 0x77777f, 0.0, w);
    }
    let (now, shown) = (crate::local_minutes(), shown_ais(facts.ais, &facts.settings.asleep));
    for (i, source) in SOURCES.iter().enumerate() {
        let (x, y) = (s.left + (i / 4) as f32 * (w + 8.0), y + 25.0 + (i % 4) as f32 * 38.0);
        let (state, asleep) = (&facts.ais[i], facts.settings.asleep.0[i]);
        let lit = shown.iter().any(|(there, _)| *there == i);
        let (text, color) = match (state.failure, source.access) {
            (Some(Failure::Missing), Access::Tool(_, name)) => (tf!("Avec {}", "With {}", say(name)), DIM),
            (Some(Failure::Missing), Access::Key) => (t("Relier", "Link").into(), DIM),
            _ if asleep => (t("Masquée", "Hidden").into(), DIM),
            (Some(Failure::Refused), Access::Key) => (t("Clé refusée", "Key refused").into(), HOT),
            (Some(Failure::Refused), _) => (t("Pas connecté", "Not signed in").into(), HOT),
            (Some(Failure::Silent), _) => (t("Ne répond pas", "No response").into(), HOT),
            _ => (state.usage.as_ref().map_or(t("Lecture…", "Reading…").into(), |u| summary(u, now)), DIM),
        };
        let action = Action::Ai(i);
        s.plate(x, y, w, lit, action);
        s.c.text(source.name, x + 12.0, y + 15.0, 12.0, Regular, if lit { ON } else { DIM }, 0.0, w - 46.0);
        s.c.text(&text, x + 12.0, y + 27.5, 10.0, Regular, color, 0.0, w - 46.0);
        s.tick(x + w - 23.0, y + 11.5, lit);
        s.zone(action, x, y, w, 34.0);
    }
    let below = y + 197.0;
    match (s.panel.forget, &s.panel.note) {
        (Some(source), _) => {
            let left = s.button(s.right(), below - 18.0, t("Oublier la clé", "Forget the key"), false, Action::Forget(source));
            s.c.text(&tf!("{} est masquée, sa clé reste ici.", "{} is hidden, its key stays here.", SOURCES[source].name), s.left, below, 11.5, Regular, DIM, 0.0, left - s.left - 8.0);
        }
        (None, Some((trouble, text))) => s.notes(below, &[(text, *trouble)]),
        _ => s.notes(below, &[(t("Une limite devient orange à partir de 80 %. Clés chiffrées sur ce PC.", "A limit turns orange from 80%. Keys are encrypted on this PC."), false)]),
    }
}

fn github(s: &mut Sheet, facts: &Facts, y: f32) {
    if !s.panel.gh {
        s.label(s.left, y, 250.0, t("Outil gh introuvable", "gh tool not found"), t("La carte lit GitHub avec l’outil officiel gh", "The card reads GitHub with the official gh tool"), HOT);
        s.button(s.right(), y + 8.0, t("L’installer", "Install it"), true, Action::Gh);
        s.notes(y + 72.0, &[(t("Une fois installé, connecte-le avec la commande « gh auth login »,", "Once installed, sign in with the command “gh auth login”,"), false), (t("puis rouvre cette fenêtre.", "then reopen this window."), false)]);
        return;
    }
    let below = y + 88.0;
    s.c.text(t("Compte suivi", "Followed account"), s.left, y + 21.0, 12.0, Regular, DIM, 0.0, 200.0);
    let changed = s.panel.field.text.trim() != facts.settings.github;
    let mut w = WIDE;
    if changed {
        w = s.button(s.right(), y + 34.0, t("Valider", "Save"), true, Action::Apply) - 8.0 - s.left;
    }
    s.field(y + 30.0, w, t("Ton compte connecté", "Your signed-in account"));
    let known = facts.login.map(|l| tf!("Contributions de {l}.", "Contributions of {l}."));
    match &s.panel.note {
        Some((trouble, text)) => s.notes(below, &[(text, *trouble)]),
        None if facts.trouble(GITHUB) => s.notes(below, &[(t("GitHub ne répond pas pour ce compte.", "GitHub does not respond for this account."), true), (t("Vérifie le nom, ou connecte l’outil gh avec « gh auth login ».", "Check the name, or sign in to gh with “gh auth login”."), false)]),
        None => s.notes(below, &[(known.as_deref().unwrap_or(t("En attente de GitHub…", "Waiting for GitHub…")), false), (t("Laisse vide pour suivre le compte connecté à l’outil gh.", "Leave empty to follow the account signed in to gh."), false)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards;
    use crate::usage::{Asleep, Money, Span, State, Usage, Window};

    /// Le 10 juin 2026 à 14 h 32.
    const NOW: i64 = 20_614 * 1440 + 872;

    fn city(name: &str, region: &str) -> City {
        City { name: name.into(), region: region.into(), latitude: 0.0, longitude: 0.0 }
    }

    /// Les mêmes images sur un écran réglé à 150 %, ou à `ECHELLE` ; seul, car elles remplacent les autres : `cargo test -- --ignored echelle`.
    #[test]
    #[ignore]
    fn echelle() {
        crate::draw::set_scale(std::env::var("ECHELLE").ok().and_then(|e| e.parse().ok()).unwrap_or(150));
        for lang in Lang::ALL {
            lang.set();
            pages();
            cards::tests::apercus();
            cards::tests::apercus_flux();
        }
    }

    #[test]
    fn pages_en_anglais() {
        Lang::English.set();
        pages();
    }

    /// Chaque page, dans ses différents états ; les images vont dans `target/` pour être regardées.
    #[test]
    fn pages() {
        let base = Settings { city: Some(city("Nantes", "Loire-Atlantique, France")), ..Default::default() };
        let missing: States = std::array::from_fn(|_| State { usage: None, failure: Some(Failure::Missing) });
        let (mut linked_ais, mut odd_ais) = (missing.clone(), missing.clone());
        let limit = |used| Usage { windows: vec![Window { span: Span::Week, used, reset: i64::MAX }], money: None };
        let money = |amount, left| Usage { windows: Vec::new(), money: Some(Money { amount, left, sign: '$' }) };
        linked_ais[0].receive(Ok(limit(61)));
        linked_ais[1].receive(Ok(limit(100)));
        linked_ais[2] = State::default();
        linked_ais[4].receive(Ok(money(12480.0, false)));
        linked_ais[6].receive(Ok(money(74.5, true)));
        odd_ais[0].receive(Err(Failure::Silent));
        odd_ais[1].receive(Err(Failure::Refused));
        odd_ais[4].receive(Err(Failure::Refused));
        odd_ais[5] = State::default();
        let odd = Settings { hidden: std::array::from_fn(|c| [MUSIC, GITHUB, YEAR, PC].contains(&c)), muted: vec!["Slack".into(), "Visual Studio Code".into()], ..base.clone() };
        let (ready, refused) = (Agenda::Ready(Vec::new(), None), Agenda::Ready(Vec::new(), Some("Outlook")));
        let sample = |page: usize| match page {
            CLOCK => Some(cards::clock(&cards::Moment { year: 2026, hour: 16, minute: 5, weekday: 3, day: 23, month: 12 }, false)),
            WEATHER => Some(cards::example(WEATHER, 872, page == WEATHER)),
            AGENDA => Some(cards::example(AGENDA, 872, true)),
            NOTIFICATIONS => Some(cards::notifications(&[], true)),
            GITHUB => Some(cards::github(None, false)),
            AI => Some(cards::example(AI, 872, false)),
            MUSIC => Some(cards::music_base(&cards::Track { title: t("Rien en lecture", "Nothing playing").into(), artist: "Spotify".into(), ..Default::default() }, true)),
            LAYOUT.. => None,
            page => Some(cards::example(page, NOW, Layout::default().places[page].wide)),
        };
        let check = |name: &str, panel: &Panel, facts: Facts| {
            let (image, zones) = view(panel, &facts);
            let size = size_of(panel, facts.screen);
            cards::tests::save(name, &image);
            // Les noms de villes et d'applications peuvent être trop longs, pas les textes de Luciole.
            cards::tests::nothing_cut(&["interminable", "Bouzemont", "Outil Capture", "PowerToys", "Visual Studio Code"]);
            for (i, a) in zones.iter().enumerate() {
                assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.w <= size.0 as f32 && a.y + a.h <= size.1 as f32, "{name} : {:?} dépasse", a.action);
                assert_eq!(hit(&zones, (a.x + a.w / 2.0) as i32, (a.y + a.h / 2.0) as i32), Some(a.action), "{name} : zone recouverte");
                // Seul le choix de la largeur se pose sur une carte.
                let over = |b: &Zone| matches!((a.action, b.action), (Action::Wide(c, _), Action::Tile(d)) if c == d);
                assert!(zones[..i].iter().all(|b| over(b) || a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y), "{name} : {:?} chevauche", a.action);
            }
        };
        let version = Version::Current;
        let some_app = |name: &str, blocked| App { name: name.into(), logo: crate::draw::Logo::of(name), blocked };
        let apps: Vec<App> = ["Slack", "PowerToys (Preview)", "WhatsApp", "mail.google.com", "Teams", "Visual Studio Code", "Outil Capture d’écran", "Spotify", "NordVPN", "Discord"].iter().map(|n| some_app(n, *n == "Discord")).collect();
        let wall: Vec<Canvas> = (0..COUNT).map(|card| cards::example(card, NOW, Layout::default().places[card].wide)).collect();
        let todo = Tasks::default();
        let trips = [("aout", dates::days(2026, 8, 30)), ("jour", NOW / 1440), ("passe", NOW / 1440 - 1), ("loin", dates::days(2027, 9, 29))]
            .map(|(name, day)| (name, Settings { target: Some(year::Target { day, name: "Le voyage".into() }), ..base.clone() }));
        let facts = |page, settings, agenda, linked, failed: &[usize]| Facts { version: &version, apps: Some(&apps), settings, card: sample(page), all: &wall, seen: [true; COUNT], screen: (1920.0, 1040.0), agenda, linked, ais: if failed.is_empty() { if linked == [false; 2] { &missing } else { &linked_ais } } else { &odd_ais }, login: Some("un-compte"), failed: std::array::from_fn(|i| failed.contains(&i)), tasks: &todo, batteries: &[], today: NOW / 1440 };
        for page in (0..=LAST).filter(|p| *p != LAYOUT) {
            let mut p = Panel { startup: true, gh: true, ..Default::default() };
            p.enter(page, &base);
            check(&format!("page-{page}"), &p, facts(page, &base, &ready, [true, true], &[]));
            // Le menu suit le rang des pages : les flèches du clavier descendent comme l'œil.
            let mut menu: Vec<Zone> = view(&p, &facts(page, &base, &ready, [true, true], &[])).1.into_iter().filter(|z| matches!(z.action, Action::Page(_))).collect();
            menu.sort_by(|a, b| a.y.total_cmp(&b.y));
            assert_eq!(menu.iter().map(|z| z.action).collect::<Vec<_>>(), (0..=LAST).map(Action::Page).collect::<Vec<_>>());
            check(&format!("page-{page}-neuf"), &p, facts(page, &base, &Agenda::Missing, [false; 2], &[]));
            check(&format!("page-{page}-soucis"), &p, facts(page, &odd, &refused, [false, true], &[WEATHER, NOTIFICATIONS, GITHUB]));
        }
        let mut p = Panel { page: WEATHER, focus: Some(Action::City(1)), keys: true, ..Default::default() };
        p.field.set("Saint-Den");
        p.search = Search::Found(vec![city("Saint-Denis", "Réunion"), city("Saint-Denis", "Seine-Saint-Denis, France"), city("Saint-Rémy-en-Bouzemont-Saint-Genest-et-Isson", "Marne, France"), city("Saint-Denis", "Aude, France")]);
        check("page-villes", &p, facts(WEATHER, &base, &ready, [true, true], &[]));
        (p.focus, p.caret) = (Some(Action::Field), true);
        p.search = Search::Waiting;
        check("page-recherche", &p, facts(WEATHER, &base, &ready, [true, true], &[]));
        let mut p = Panel { page: GITHUB, gh: true, focus: Some(Action::Field), caret: true, ..Default::default() };
        check("page-champ", &p, facts(GITHUB, &base, &ready, [true, true], &[]));
        p.field.set("octocat");
        p.field.all = true;
        check("page-compte", &p, facts(GITHUB, &base, &ready, [true, true], &[]));
        let p = Panel { page: AGENDA, confirm: Some(0), focus: Some(Action::Remove(0)), keys: true, hover: Some(Action::Link(1)), note: Some((true, t("Il n’y a pas de lien d’agenda dans le presse-papiers. Une phrase longue passe ainsi sur la deuxième ligne.", "There is no calendar link in the clipboard. A long sentence continues on the second line this way.").into())), ..Default::default() };
        check("page-retrait", &p, facts(AGENDA, &base, &ready, [true, false], &[]));
        let mut p = Panel { page: WEATHER, ..Default::default() };
        p.field.set("Niort");
        p.point(212, false);
        assert!(p.field.all);
        for (tour, x) in [(None, 212), (Some(2), 44)] {
            p.tour = tour;
            let caret = |p: &mut Panel, x| { p.point(x, true); (p.field.caret, p.field.all) };
            assert_eq!([caret(&mut p, x), caret(&mut p, x + measure("Ni", 13.0, Regular) as i32), caret(&mut p, x + 300)], [(0, false), (2, false), (5, false)]);
        }
        // La disposition : telle quelle, en plein geste, puis en bas à gauche avec d'autres largeurs, sur plusieurs écrans.
        let every = [true; COUNT];
        let small = |settings: &Settings, screen| (0..COUNT).map(|card| cards::example(card, 872, settings.layout.places[card].wide).shrink(reduction(screen))).collect::<Vec<_>>();
        let wide = (1920.0, 1040.0);
        let tiles = small(&base, wide);
        let mut p = Panel { page: LAYOUT, pick: AGENDA, hover: Some(Action::Tile(CLOCK)), ..Default::default() };
        let mut seen = every;
        (seen[MUSIC], seen[NOTIFICATIONS]) = (false, false);
        check("disposition", &p, Facts { all: &tiles, seen, ..facts(LAYOUT, &base, &ready, [true, true], &[]) });
        let b = board(wide);
        let (x, y) = (b.x as i32 + b.size.0 as i32 - 20, b.y as i32 + 20);
        p.grab(MUSIC, x, y, &base, wide);
        p.pull(x + 3, y);
        assert_eq!(p.dropped(&base, wide), base.layout, "un clic qui tremble ne déplace rien");
        p.pull(x - (3.0 * 162.0 * b.k) as i32, y + (2.2 * 162.0 * b.k) as i32);
        let moved = p.dropped(&base, wide);
        assert_eq!((moved.places[MUSIC].col, moved.places[MUSIC].row), (3, 2));
        check("disposition-geste", &p, Facts { all: &tiles, ..facts(LAYOUT, &base, &ready, [true, true], &[]) });
        let grid = layout::grid(wide.0, wide.1);
        let other = Settings { layout: [(CLOCK, true), (WEATHER, true), (MUSIC, false), (GITHUB, true), (NOTIFICATIONS, false)].into_iter().fold(base.layout.corner(every, grid, true, true), |l, (card, two)| l.resize(every, grid, card, two)), ..base.clone() };
        for (name, screen) in [("bas", wide), ("portable", (1366.0, 728.0)), ("ultra-large", (3440.0, 1392.0)), ("debout", (1080.0, 1872.0)), ("minuscule", (853.0, 440.0))] {
            check(&format!("disposition-{name}"), &Panel { page: LAYOUT, pick: CLOCK, ..Default::default() }, Facts { all: &small(&other, screen), screen, ..facts(LAYOUT, &other, &ready, [true, true], &[]) });
        }
        let none = Settings { hidden: every, ..Default::default() };
        check("disposition-vide", &Panel { page: LAYOUT, ..Default::default() }, Facts { all: &tiles, ..facts(LAYOUT, &none, &ready, [true, true], &[]) });
        for service in 0..GUIDES.len() {
            let page = if source_of(service).is_some() { AI } else { AGENDA };
            let mut p = Panel { page, wait: Some(service), ..Default::default() };
            check(&format!("guide-{service}"), &p, facts(page, &base, &ready, [false; 2], &[]));
            check(&format!("guide-refus-{service}"), &p, facts(page, &base, &ready, [false; 2], &[GITHUB]));
            p.tour = Some(4);
            p.note = Some((true, t("Ce n’est pas le bon lien. Reprends celui de l’étape 4.", "That is not the right link. Use the one from step 4.").into()));
            check(&format!("guide-accueil-{service}"), &p, facts(page, &base, &ready, [false; 2], &[GITHUB]));
            // Rien n'est coupé : chaque explication tient sur ses deux lignes.
            let fits = |text: &str, size, max| measure(crate::draw::wrap(text, size, Regular, max).1, size, Regular) <= max;
            assert!(fits(say(GUIDES[service].blocked), 11.5, WIDE));
            let buttons: f32 = GUIDES[service].sites.iter().map(|(name, _)| say(*name)).chain([t("Annuler", "Cancel")]).map(|name| measure(name, 12.0, Semibold) + 32.0).sum();
            assert!(buttons <= WIDE && measure(say(GUIDES[service].title), 16.0, Semibold) <= 300.0);
            for (title, detail, _) in GUIDES[service].steps {
                assert!(measure(say(*title), 13.0, Semibold) <= TEXT && fits(say(*detail), 11.5, TEXT), "{title:?}");
            }
        }
        let p = Panel { page: NOTIFICATIONS, sheet: 1, ..Default::default() };
        check("page-suite", &p, facts(NOTIFICATIONS, &base, &ready, [true, true], &[]));
        check("page-muettes", &Panel { page: NOTIFICATIONS, hover: Some(Action::App(5)), ..Default::default() }, facts(NOTIFICATIONS, &odd, &ready, [true, true], &[]));
        check("page-sans-applications", &p, Facts { apps: Some(&[]), ..facts(NOTIFICATIONS, &base, &ready, [true, true], &[]) });
        check("page-github-outil", &Panel { page: GITHUB, ..Default::default() }, facts(GITHUB, &base, &ready, [true, true], &[]));
        let p = Panel { page: AI, forget: Some(6), keys: true, focus: Some(Action::Forget(6)), hover: Some(Action::Ai(1)), ..Default::default() };
        let asleep = Settings { asleep: Asleep(std::array::from_fn(|i| i == 6 || i == 2)), ..base.clone() };
        check("page-ia-oublier", &p, facts(AI, &asleep, &ready, [true, true], &[]));
        let p = Panel { page: AI, note: Some((false, t("Clé d’Anthropic enregistrée.", "Anthropic key saved.").into())), hover: Some(Action::Ai(3)), ..Default::default() };
        check("page-ia-note", &p, facts(AI, &asleep, &ready, [true, true], &[]));
        for (name, version) in [("prete", Version::Ready("1.12.0".into())), ("telecharge", Version::Loading("1.12.0".into())), ("echec", Version::Broken(t("Le téléchargement n’a pas abouti", "The download failed"))), ("cherche", Version::Checking)] {
            check(&format!("version-{name}"), &Panel { page: GENERAL, ..Default::default() }, Facts { version: &version, ..facts(GENERAL, &base, &ready, [true, true], &[]) });
        }
        // Les tâches, sur une puis plusieurs pages, et le calendrier sur ses mois les plus longs.
        for count in [3, 15] {
            let mut list = Tasks::default();
            for i in 0..count {
                list.add(&if i == 1 { "Une tâche au nom franchement interminable, écrite d’un trait, pour voir".into() } else { format!("Tâche {i}") });
            }
            list.toggle(0, 1);
            let mut p = Panel { page: TODO, hover: Some(Action::Drop(2)), focus: Some(Action::Field), caret: true, ..Default::default() };
            check(&format!("page-taches-{count}"), &p, Facts { tasks: &list, ..facts(TODO, &base, &ready, [true, true], &[]) });
            (p.sheet, p.hover) = (9, Some(Action::Task(13)));
            p.field.set("Acheter du pain");
            p.note = Some((true, t("La liste est pleine : coche ou retire une tâche.", "The list is full: check or remove a task.").into()));
            check(&format!("page-taches-{count}-fin"), &p, Facts { tasks: &list, ..facts(TODO, &base, &ready, [true, true], &[]) });
        }
        for (name, s) in &trips {
            let mut p = Panel { hover: s.target.as_ref().map(|t| Action::Day(t.day + 1)), ..Default::default() };
            p.enter(YEAR, s);
            check(&format!("page-annee-{name}"), &p, facts(YEAR, s, &ready, [true, true], &[]));
            p.field.set("Mon anniversaire");
            p.month = Some(2030 * 12 + 8);
            check(&format!("page-annee-{name}-2"), &p, facts(YEAR, s, &ready, [true, true], &[]));
        }
        for n in 1..3 {
            let found: Vec<Battery> = crate::machine::example().into_iter().take(n).collect();
            check(&format!("page-batteries-{n}"), &Panel { page: BATTERIES, ..Default::default() }, Facts { batteries: &found, ..facts(BATTERIES, &base, &ready, [true, true], &[]) });
        }
        // La présentation, avec tous les outils puis comme sur un PC tout neuf.
        let empty = Settings::default();
        for (name, settings, tools) in [("accueil", &base, true), ("neuf", &empty, false)] {
            for (i, step) in steps(settings).into_iter().enumerate() {
                let mut p = Panel { startup: true, gh: tools, ..Default::default() };
                p.step(i, settings);
                assert_eq!(p.page, if let Step::Setup(card) = step { card } else { GENERAL });
                check(&format!("{name}-{i}"), &p, facts(p.page, settings, &Agenda::Missing, [false; 2], &[]));
            }
        }
        let mut p = Panel { keys: true, focus: Some(Action::Show(GITHUB)), hover: Some(Action::Show(WEATHER)), ..Default::default() };
        p.step(MODULES, &odd);
        check("accueil-choix", &p, facts(GENERAL, &odd, &ready, [false; 2], &[]));
        p.step(MORE, &odd);
        check("accueil-plus", &p, facts(GENERAL, &odd, &ready, [false; 2], &[]));
        p.step(7, &odd);
        check("accueil-fin", &p, facts(GENERAL, &odd, &ready, [false; 2], &[]));
        let mut p = Panel { gh: true, ..Default::default() };
        p.step(3, &base);
        p.search = Search::Found(vec![city("Nantes", "Loire-Atlantique, France"); 4]);
        check("accueil-villes", &p, facts(WEATHER, &base, &ready, [false; 2], &[]));
    }

    #[test]
    fn clavier() {
        let p = Panel { page: CLOCK, ..Default::default() };
        let s = Settings::default();
        let facts = Facts { version: &Version::Unknown, apps: None, settings: &s, card: None, all: &[], seen: [true; COUNT], screen: (1920.0, 1040.0), agenda: &Agenda::Missing, linked: [false; 2], ais: &Default::default(), login: None, failed: [false; COUNT], tasks: &Tasks::default(), batteries: &[], today: 0 };
        let zones = view(&p, &facts).1;
        let mut at = None;
        let tour: Vec<_> = (0..6).map(|_| { at = next(&zones, CLOCK, at, false); at.unwrap() }).collect();
        assert_eq!(tour, [Action::Page(CLOCK), Action::Wide(CLOCK, false), Action::Wide(CLOCK, true), Action::Show(CLOCK), Action::Close, Action::Page(CLOCK)]);
        assert_eq!(next(&zones, CLOCK, Some(Action::Page(CLOCK)), true), Some(Action::Close));
        assert_eq!(next(&zones, CLOCK, Some(Action::City(2)), false), Some(Action::Page(CLOCK)));
    }

    #[test]
    fn etapes() {
        let mut s = Settings::default();
        assert_eq!(steps(&s).len(), 9);
        (s.hidden[WEATHER], s.hidden[GITHUB], s.hidden[MUSIC]) = (true, true, true);
        assert_eq!(steps(&s), [Step::Welcome, Step::Modules, Step::More, Step::Setup(AGENDA), Step::Setup(NOTIFICATIONS), Step::Setup(AI), Step::Done]);
        let mut p = Panel::default();
        p.step(99, &s);
        assert_eq!(p.tour, Some(6));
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

#[cfg(test)]
mod cost {
    use super::*;

    /// Coût d'un mouvement de souris dans la disposition : `cargo test --release -- --ignored --nocapture geste`.
    #[test]
    #[ignore]
    fn geste() {
        let (settings, screen) = (Settings::default(), (1920.0, 1032.0));
        let tiles: Vec<Canvas> = (0..COUNT).map(|c| crate::cards::example(c, 872, settings.layout.places[c].wide).shrink(reduction(screen))).collect();
        let facts = Facts { version: &Version::Current, apps: None, settings: &settings, card: None, all: &tiles, seen: [true; COUNT], screen, agenda: &Agenda::Missing, linked: [false; 2], ais: &Default::default(), login: None, failed: [false; COUNT], tasks: &Tasks::default(), batteries: &[], today: 0 };
        let mut p = Panel { page: LAYOUT, ..Default::default() };
        let b = board(screen);
        p.grab(MUSIC, (b.x + b.size.0) as i32 - 20, 80, &settings, screen);
        assert!(p.drag.is_some());
        let start = std::time::Instant::now();
        for i in 0..100 {
            p.pull(700 - i, 100 + i);
            assert!(!view(&p, &facts).0.px.is_empty());
        }
        println!("{:.2} ms par mouvement", start.elapsed().as_secs_f32() * 10.0);
    }
}
