//! Le film de présentation, la bannière et l'image de partage, dessinés avec les vraies cartes de Luciole.
//! Tout est fonction du temps : deux rendus donnent les mêmes images. `python outils/film.py` lance tout et range les fichiers.
//!   cargo test --release -- --ignored film::film    fait target/film.mp4, avec ffmpeg
//!   cargo test --release -- --ignored images        fait target/film-*.ppm aux instants de IMAGES="0 3.5 12"
//!   cargo test --release -- --ignored affiches      fait target/banniere.pam, target/partage.pam et target/bouton.pam

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::io::Write;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{OnceLock, mpsc::sync_channel};

use crate::agenda::Event;
use crate::cards::{self, Agenda, COVER_CELLS, GitHub, Group, Moment, Next, Track, WEEKS, Weather};
use crate::draw::{Canvas, HOT, Logo, ON, Weight, Weight::*, measure, set_scale};
use crate::lang::Lang;
use crate::layout::{self, Layout, Places};
use crate::panel::{self, Action, Facts, Panel, Version};
use crate::settings::{City, Settings};
use crate::usage::{Failure, Span, State, States, Usage, Window};
use crate::{AGENDA, AI, CLOCK, COUNT, EXTRA, GITHUB, MUSIC, NOTIFICATIONS, WEATHER};

const FPS: usize = 60;
const W: f32 = 1920.0;
const H: f32 = 1080.0;
const MID: (f32, f32) = (W / 2.0, H / 2.0);
/// Pas du champ de points.
const G: f32 = 20.0;
const BACK: u32 = 0x040405;
const FAINT: u32 = 0x3d3d45;

// ------------------------------------------------------------------------ Le temps

/// L'ouverture, puis un arrêt par carte, le bureau, la disposition, les chiffres et la fin, qui rejoint le début.
const INTRO: f32 = 2.0;
const STEP: f32 = 2.0;
const ORDER: [usize; 7] = [CLOCK, WEATHER, MUSIC, GITHUB, AI, NOTIFICATIONS, AGENDA];
const TITLES: [&str; 7] = ["One dot per minute.", "The next hours at a glance.", "Your music, only when it plays.", "Half a year of contributions.", "What is left of your AI plans.", "Only from the apps you choose.", "What comes next in your day."];
const SLOGAN: &str = "Small widgets for your Windows desktop";
const DESK: f32 = INTRO + 7.0 * STEP;
const PLACE: f32 = DESK + 2.7;
const FIGURES: f32 = PLACE + 3.3;
const LAST: f32 = FIGURES + 3.2;
const END: f32 = LAST + 3.0;

fn clamp(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// Avancement entre deux instants, de 0 à 1.
fn ramp(t: f32, from: f32, to: f32) -> f32 {
    clamp((t - from) / (to - from))
}

fn out(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(4)
}

fn in_out(x: f32) -> f32 {
    if x < 0.5 { 8.0 * x.powi(4) } else { 1.0 - 8.0 * (1.0 - x).powi(4) }
}

fn soft(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

fn between(a: (f32, f32), b: (f32, f32), k: f32) -> (f32, f32) {
    (lerp(a.0, b.0, k), lerp(a.1, b.1, k))
}

// ------------------------------------------------------------------------ L'image

type Rgb = [f32; 3];

fn rgb(c: u32) -> Rgb {
    [16, 8, 0].map(|s| (c >> s & 255) as f32)
}

fn blend(a: Rgb, b: Rgb, k: f32) -> Rgb {
    [0, 1, 2].map(|i| lerp(a[i], b[i], k))
}

/// Une image en construction ; les mesures sont celles d'une image de 1920 de large, `k` les met à l'échelle.
struct Frame {
    k: f32,
    w: i32,
    h: i32,
    px: Vec<Rgb>,
}

impl Frame {
    fn new(w: f32, h: f32, k: f32) -> Self {
        let (w, h) = ((w * k).round() as i32, (h * k).round() as i32);
        Self { k, w, h, px: vec![rgb(BACK); (w * h) as usize] }
    }

    fn put(&mut self, x: i32, y: i32, color: Rgb, cover: f32) {
        if cover > 0.0 && x >= 0 && y >= 0 && x < self.w && y < self.h {
            let p = &mut self.px[(y * self.w + x) as usize];
            *p = blend(*p, color, cover.min(1.0));
        }
    }

    fn area(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> (std::ops::Range<i32>, std::ops::Range<i32>) {
        let k = self.k;
        (((x0 * k).floor() as i32).max(0)..((x1 * k).ceil() as i32).min(self.w), ((y0 * k).floor() as i32).max(0)..((y1 * k).ceil() as i32).min(self.h))
    }

    /// Un trait à bouts ronds ; un point quand ses deux bouts se confondent.
    fn stroke(&mut self, a: (f32, f32), b: (f32, f32), r: f32, color: Rgb, alpha: f32) {
        let k = self.k;
        let (xs, ys) = self.area(a.0.min(b.0) - r - 1.0, a.1.min(b.1) - r - 1.0, a.0.max(b.0) + r + 1.0, a.1.max(b.1) + r + 1.0);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let long = dx * dx + dy * dy;
        for y in ys {
            for x in xs.clone() {
                let (px, py) = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k);
                let s = if long > 0.0 { clamp(((px - a.0) * dx + (py - a.1) * dy) / long) } else { 0.0 };
                let d = (px - a.0 - s * dx).hypot(py - a.1 - s * dy);
                self.put(x, y, color, clamp((r - d) * k + 0.5) * alpha);
            }
        }
    }

    fn dot(&mut self, x: f32, y: f32, r: f32, color: Rgb, alpha: f32) {
        self.stroke((x, y), (x, y), r, color, alpha);
    }

    fn plate(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Rgb, alpha: f32) {
        let (k, (xs, ys)) = (self.k, self.area(x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0));
        for py in ys {
            for px in xs.clone() {
                let qx = ((px as f32 + 0.5) / k - x - w / 2.0).abs() - w / 2.0 + r;
                let qy = ((py as f32 + 0.5) / k - y - h / 2.0).abs() - h / 2.0 + r;
                let d = qx.max(qy).min(0.0) + qx.max(0.0).hypot(qy.max(0.0)) - r;
                self.put(px, py, color, clamp(0.5 - d * k) * alpha);
            }
        }
    }

    /// Pose une image de `units` de large, son coin en (`x`, `y`), agrandie `zoom` fois. `mask` dit ce qui s'en voit, en chaque point de l'écran.
    fn sprite(&mut self, image: &Canvas, units: f32, (x, y): (f32, f32), zoom: f32, mask: impl Fn(f32, f32) -> f32) {
        let mut texels = image.pw as f32 / units / zoom / self.k;
        let mut small: Option<Canvas> = None;
        // Une image trop fine pour sa taille scintillerait : on la réduit d'abord de moitié.
        while texels > 2.6 {
            let half = small.as_ref().unwrap_or(image).shrink(0.5);
            texels = half.pw as f32 / units / zoom / self.k;
            small = Some(half);
        }
        let image = small.as_ref().unwrap_or(image);
        self.tex(image, texels, (x, y), units * zoom, mask);
    }

    fn tex(&mut self, image: &Canvas, texels: f32, (x, y): (f32, f32), width: f32, mask: impl Fn(f32, f32) -> f32) {
        let k = self.k;
        let height = width * image.ph as f32 / image.pw as f32;
        let (xs, ys) = self.area(x, y, x + width, y + height);
        let at = |u: i32, v: i32| if u >= 0 && v >= 0 && u < image.pw && v < image.ph { image.px[(v * image.pw + u) as usize] } else { 0 };
        let part = |p: u32, s: u32| (p >> s & 255) as f32;
        for py in ys {
            for px in xs.clone() {
                let seen = mask((px as f32 + 0.5) / k, (py as f32 + 0.5) / k);
                if seen <= 0.0 {
                    continue;
                }
                let mut sum = [0.0f32; 4];
                for (ox, oy) in [(0.375, 0.125), (0.875, 0.375), (0.125, 0.625), (0.625, 0.875)] {
                    let (u, v) = ((px as f32 + ox - x * k) * texels - 0.5, (py as f32 + oy - y * k) * texels - 0.5);
                    let (iu, iv, fu, fv) = (u.floor() as i32, v.floor() as i32, u - u.floor(), v - v.floor());
                    for (du, dv, share) in [(0, 0, (1.0 - fu) * (1.0 - fv)), (1, 0, fu * (1.0 - fv)), (0, 1, (1.0 - fu) * fv), (1, 1, fu * fv)] {
                        let p = at(iu + du, iv + dv);
                        (0..4).for_each(|i| sum[i] += part(p, [16, 8, 0, 24][i]) * share);
                    }
                }
                let alpha = sum[3] / 1020.0;
                if alpha > 0.0 {
                    self.put(px, py, [0, 1, 2].map(|i| (sum[i] / 4.0 / alpha).min(255.0)), alpha * seen);
                }
            }
        }
    }
}

thread_local! {
    static WORDS: RefCell<HashMap<(String, u32, bool), Rc<Canvas>>> = RefCell::new(HashMap::new());
    static STILLS: RefCell<HashMap<(usize, bool, u32), Rc<Canvas>>> = RefCell::new(HashMap::new());
}

/// Un texte blanc sur noir, à deux fois sa taille.
fn word(text: &str, size: f32, weight: Weight) -> Rc<Canvas> {
    WORDS.with_borrow_mut(|all| {
        all.entry((text.into(), size as u32, weight == Semibold)).or_insert_with(|| {
            set_scale(200);
            let mut c = Canvas::sheet(measure(text, size, weight).ceil() as i32 + 8, (size * 1.6) as i32);
            c.text(text, 4.0, size * 1.1, size, weight, 0xffffff, 0.0, 4000.0);
            // Le noir devient transparent.
            c.px.iter_mut().for_each(|p| *p = (*p & 255) * 0x0101_0101);
            Rc::new(c)
        }).clone()
    })
}

impl Frame {
    /// Texte dont les mots montent un à un entre `from` et `to`. `anchor` : 0 gauche, 0.5 centre.
    fn title(&mut self, text: &str, (x, y): (f32, f32), size: f32, weight: Weight, color: u32, anchor: f32, (t, from, to): (f32, f32, f32)) {
        let gone = ramp(t, to - 0.22, to);
        let mut left = x - measure(text, size, weight) * anchor;
        for (i, piece) in text.split(' ').enumerate() {
            let show = out(ramp(t, from + i as f32 * 0.055, from + i as f32 * 0.055 + 0.5));
            let alpha = show * (1.0 - gone);
            if alpha > 0.0 {
                let image = word(piece, size, weight);
                let ink = rgb(color);
                self.ink(&image, (left - 4.0, y - size * 1.1 + 18.0 * (1.0 - show)), ink, alpha);
            }
            left += measure(piece, size, weight) + measure(" ", size, weight);
        }
    }

    /// Un mot, dans une couleur.
    fn ink(&mut self, image: &Canvas, at: (f32, f32), color: Rgb, alpha: f32) {
        if color == [255.0; 3] || color == rgb(ON) {
            return self.tex(image, 2.0 / self.k, at, image.pw as f32 / 2.0, |_, _| alpha);
        }
        let mut tinted = image.clone();
        tinted.px.iter_mut().for_each(|p| {
            let a = *p >> 24;
            *p = a << 24 | ((color[0] as u32 * a / 255) << 16) | ((color[1] as u32 * a / 255) << 8) | (color[2] as u32 * a / 255);
        });
        self.tex(&tinted, 2.0 / self.k, at, image.pw as f32 / 2.0, |_, _| alpha);
    }
}

// ------------------------------------------------------------------------ Les cartes

/// Taille des cartes quand on les voit de près, et sur le bureau.
const NEAR: f32 = 4.2;
const FAR: f32 = 1.15;
/// Écart entre deux cartes de la bande.
const APART: f32 = 1640.0;
/// Hauteur des cartes de la bande.
const LEVEL: f32 = -42.0;

fn begin(k: usize) -> f32 {
    INTRO + STEP * k as f32
}

/// Avancement de ce que montre la carte `k`.
fn play(k: usize, t: f32) -> f32 {
    in_out(ramp(t, begin(k) + 0.55, begin(k) + 1.6)).powf(0.9)
}

/// Une pochette : un soleil bas sur l'eau, derrière des collines.
fn cover() -> Vec<u32> {
    let mix = crate::draw::mix;
    (0..COVER_CELLS as i32).map(|i| {
        let (x, y) = ((i % 41) as f32, (i / 41) as f32);
        let sky = if y < 14.0 { mix(0x2b1d6b, 0xb04a9c, y / 14.0) } else { mix(0xb04a9c, 0xff8f6b, (y - 14.0) / 14.0) };
        let sun = (x - 21.0).hypot(y - 19.0) < 9.5;
        let hill = 27.0 - 3.5 * (x * 0.21 + 0.6).sin() - 2.0 * (x * 0.47).sin();
        let near = 31.0 + 2.5 * (x * 0.16 + 2.4).sin();
        match () {
            _ if y > near => mix(0x160f38, 0x0d0a22, (y - near) / 10.0),
            _ if y > hill => mix(0x4a2a7c, 0x2c1b58, (y - hill) / 8.0),
            _ if sun => mix(0xfff0c2, 0xffb36b, clamp((y - 12.0) / 14.0)),
            _ => sky,
        }
    }).collect()
}

const DAY: [i32; 18] = [8, 9, 9, 8, 7, 6, 5, 5, 4, 4, 3, 3, 2, 2, 3, 4, 6, 8];

fn levels(count: usize) -> Vec<u8> {
    // Des semaines plus ou moins chargées, et des fins de semaine calmes.
    let noise = |i: usize| ((i as f32 * 12.9898).sin() * 43758.547).rem_euclid(1.0);
    (0..count).map(|i| {
        let week = 0.55 + 0.45 * ((i / 7) as f32 * 0.55).sin();
        let rest = if i % 7 > 4 { 0.35 } else { 1.0 };
        ((noise(i) * 0.75 + 0.45) * week * rest * 5.0).min(4.4) as u8
    }).collect()
}

const DAYS: usize = WEEKS * 7 - 3;

fn weather() -> Weather {
    Weather { degrees: 8, night: false, code: 2, next: Next::Dry, from: 14, hours: DAY.iter().map(|d| (*d, false)).collect() }
}

/// Une carte, son contenu avancé de `p` (0 à 1) et le volume de `loud`.
fn face(card: usize, p: f32, loud: f32, wide: bool, percent: u32) -> Canvas {
    set_scale(percent);
    match card {
        CLOCK => cards::clock(&Moment { year: 2026, hour: 14, minute: (32.0 * p) as u16, weekday: 2, day: 22, month: 12 }, wide),
        WEATHER => {
            let (mut c, bare) = (cards::weather(Some(&weather()), true, wide), cards::weather(Some(&Weather { hours: Vec::new(), ..weather() }), true, wide));
            // Les colonnes apparaissent derrière la luciole.
            let limit = ((169.0 + 17.0 * 7.2 * p + 3.6) * percent as f32 / 100.0) as i32;
            for (i, px) in c.px.iter_mut().enumerate().filter(|_| wide && p < 1.0) {
                if i as i32 % bare.pw > limit {
                    *px = bare.px[i];
                }
            }
            c
        }
        MUSIC => {
            let track = Track { title: "Marble Night".into(), artist: "The Caryatids".into(), cover: Some(cover()), playing: true, position: (p * 128_000.0) as i64, at: 0, stamp: 1, duration: 230_000, volume: Some(0.7 * loud) };
            cards::music(&cards::music_base(&track, wide), &track, 1)
        }
        GITHUB => cards::github(Some(&GitHub { levels: levels(((DAYS as f32 * p) as usize).max(1)), today: (31.0 * p) as u32, login: String::new() }), wide),
        AI => {
            let window = |span, used: f32, reset| Window { span, used: (used * p) as u32, reset };
            let state = |windows| {
                let mut s = State::default();
                s.receive(Ok(Usage { windows, money: None }));
                s
            };
            let a = state(vec![window(Span::Session, 42.0, NOW + 190), window(Span::Week, 61.0, NOW + 4 * 1440)]);
            let b = state(vec![window(Span::Session, 86.0, NOW + 95), window(Span::Week, 27.0, NOW + 2 * 1440)]);
            cards::ai(&[(0, &a), (1, &b)], NOW, wide)
        }
        NOTIFICATIONS => {
            let seen = |from: f32, n: f32| (n * ramp(p, from, from + 0.3)).ceil() as u32;
            let group = |name: &str, logo, text: &str, n: u32| Group { name: name.into(), logo: Logo::Known(logo), from: None, text: text.into(), ids: (0..n).collect(), open: String::new() };
            let all = [group("Discord", 0, "Theo: up for a game tonight?", seen(0.02, 4.0)), group("Slack", 1, "Lea posted the mockup in #product", seen(0.32, 12.0)), group("Teams", 2, "Marc: can we push it back?", seen(0.7, 1.0))];
            cards::notifications(&all.into_iter().filter(|g| !g.ids.is_empty()).collect::<Vec<_>>(), wide)
        }
        _ => cards::agenda(&Agenda::Ready(meetings(), None), lerp((NOW - 392) as f32 - DAWN, NOW as f32 - DAWN, p) as i64 + DAWN as i64, wide),
    }
}

/// La même, une fois pour toutes, telle qu'elle finit.
fn still(card: usize, wide: bool, percent: u32) -> Rc<Canvas> {
    if let Some(image) = STILLS.with_borrow(|all| all.get(&(card, wide, percent)).cloned()) {
        return image;
    }
    let image = Rc::new(face(card, 1.0, 1.0, wide, percent));
    STILLS.with_borrow_mut(|all| all.insert((card, wide, percent), image.clone()));
    image
}

/// Mardi 22 décembre 2026, 14 h 32.
const NOW: i64 = 20_809 * 1440 + 872;
/// Pour compter les minutes en `f32` sans perdre les unités.
const DAWN: f32 = 29_964_960.0;

fn meetings() -> Vec<Event> {
    let day = NOW - 872;
    [(570, 15, "Daily"), (660, 60, "Design review"), (900, 45, "Team meeting"), (1020, 30, "Coffee with Lea")].map(|(start, long, title)| Event { start: day + start, end: day + start + long, title: title.into(), all_day: false, home: Event::GOOGLE }).to_vec()
}

/// Où se tient la luciole sur la carte `k`, dans les mesures de la carte.
fn perch(k: usize, t: f32) -> (f32, f32) {
    let p = play(k, t);
    match ORDER[k] {
        CLOCK => {
            let a = (32.0 * p) / 60.0 * TAU - FRAC_PI_2;
            (74.0 + 61.0 * a.cos(), 74.0 + 61.0 * a.sin())
        }
        WEATHER => {
            let at = 17.0 * p;
            let y = |i: usize| 109.0 - (1 + ((DAY[i.min(17)] - 2) * 8 + 3) / 7) as f32 * 7.2;
            (169.0 + at * 7.2, lerp(y(at as usize), y(at as usize + 1), soft(at.fract())))
        }
        MUSIC => (151.5 + (p * 128.0 / 230.0 * 18.0).min(17.0) * 6.28, 76.5),
        GITHUB => {
            let (i, last) = (DAYS as f32 * p, DAYS - 1);
            (21.0 + (i / 7.0).min((last / 7) as f32) * 10.5, 21.0 + lerp(3.0, (last % 7) as f32, soft(ramp(p, 0.8, 1.0))) * 8.0)
        }
        AI => (168.5 + 17.0 * 7.235 * 0.86 * p, 65.0),
        NOTIFICATIONS => (7.5, 55.5 + 33.0 * (soft(ramp(p, 0.2, 0.45)) + soft(ramp(p, 0.55, 0.8)))),
        _ => (18.0 + (392.0 * p / 15.0).floor() * 4.98, 35.0),
    }
}

/// Centre de la carte `k` sur la bande.
fn spot(k: usize) -> (f32, f32) {
    ((k + 1) as f32 * APART, LEVEL)
}

fn on_card(k: usize, (u, v): (f32, f32)) -> (f32, f32) {
    let (x, y) = spot(k);
    (x + (u - 155.0) * NEAR, y + (v - 74.0) * NEAR)
}

/// La caméra avance de carte en carte, sans jamais tout à fait s'arrêter.
fn camera(t: f32) -> f32 {
    let t = t.min(DESK);
    static DRIFT: OnceLock<f32> = OnceLock::new();
    // Ce que la caméra parcourt encore à l'arrêt, par seconde ; rien pour l'image animée de la notice, bien plus légère ainsi.
    let drift = *DRIFT.get_or_init(|| number("DERIVE", 16.0));
    let calm = |k: usize| drift * (t - begin(k) - 1.3);
    (0..7).fold(0.0, |x, k| {
        let go = in_out(ramp(t, begin(k) - 0.02, begin(k) + 0.8));
        if go > 0.0 { lerp(x, spot(k).0 + calm(k), go) } else { x }
    })
}

// ------------------------------------------------------------------------ Le mot « Luciole »

/// Chaque lettre : sa première colonne, puis ses douze rangées de points.
const WORD: [(i32, [u8; 12]); 7] = [
    (0, [0xc0, 0xc0, 0xc0, 0xc0, 0xc0, 0xc0, 0xc0, 0xc0, 0xc0, 0xc0, 0xfe, 0xfe]),
    (9, [0, 0, 0, 0, 0xc3, 0xc3, 0xc3, 0xc3, 0xc3, 0xc3, 0xff, 0x7e]),
    (19, [0, 0, 0, 0, 0x7e, 0xff, 0xc3, 0xc0, 0xc0, 0xc3, 0xff, 0x7e]),
    (29, [0, 0, 0, 0, 0xc0, 0xc0, 0xc0, 0xc0, 0xc0, 0xc0, 0xc0, 0xc0]),
    (33, [0, 0, 0, 0, 0x7e, 0xff, 0xc3, 0xc3, 0xc3, 0xc3, 0xff, 0x7e]),
    (43, [0xc0; 12]),
    (47, [0, 0, 0, 0, 0x7e, 0xff, 0xc3, 0xff, 0xff, 0xc0, 0xff, 0x7e]),
];

/// Le point du « i », où se pose la luciole ; l'origine est le centre de l'image.
const TITTLE: (f32, f32) = (50.0, -190.0);

/// Ce point du champ fait partie du mot.
fn in_word(x: f32, y: f32) -> bool {
    let (col, row) = ((x / G).round() as i32 + 27, (y / G).round() as i32 + 10);
    (0..12).contains(&row) && WORD.iter().any(|(from, rows)| (0..8).contains(&(col - from)) && rows[row as usize] >> (7 - (col - from)) & 1 == 1)
}

/// Un chiffre de 5 x 7, neuf points par case.
fn in_digit(rows: &[u8; 7], x: f32, y: f32) -> bool {
    let (col, row) = ((x / G).round() as i32 + 25, (y / G).round() as i32 + 11);
    (0..15).contains(&col) && (0..21).contains(&row) && rows[row as usize / 3] >> (4 - col / 3) & 1 == 1
}

const SIX: [u8; 7] = [6, 8, 16, 30, 17, 17, 14];
const ZERO: [u8; 7] = [14, 17, 19, 21, 25, 17, 14];

/// S'allume avec un léger dépassement.
fn pop(x: f32) -> f32 {
    let y = x - 1.0;
    if x <= 0.0 { 0.0 } else { 1.0 + 2.4 * y.powi(3) + 1.4 * y * y }
}

/// Lumière d'un point du champ, mot et chiffres compris ; (`x`, `y`) depuis le centre de l'image.
fn letters(t: f32, x: f32, y: f32) -> f32 {
    let far = (x - TITTLE.0).hypot(y - TITTLE.1);
    if t < DESK {
        return if in_word(x, y) { 1.0 - soft(ramp(t, 1.0 + far / 1900.0, 1.3 + far / 1900.0)) } else { 0.0 };
    }
    let wave = |from: f32, d: f32| ramp(t, from + d / 1500.0, from + d / 1500.0 + 0.3);
    let side = x + 500.0;
    let six = if in_digit(&SIX, x, y) { 1.0 } else { 0.0 };
    let zero = if in_digit(&ZERO, x, y) { 1.0 } else { 0.0 };
    let turn = soft(wave(FIGURES + 1.75, side));
    let digit = pop(wave(FIGURES + 0.35, side)) * lerp(six, zero, turn) * (1.0 - soft(wave(LAST + 0.05, side)));
    digit.max(if in_word(x, y) { pop(wave(LAST + 0.8, far)) } else { 0.0 })
}

// ------------------------------------------------------------------------ La luciole

fn bezier(p: [(f32, f32); 4], s: f32) -> (f32, f32) {
    let (a, b, c) = (between(p[0], p[1], s), between(p[1], p[2], s), between(p[2], p[3], s));
    between(between(a, b, s), between(b, c, s), s)
}

/// Passe par chaque point à son heure.
fn thread(points: &[(f32, (f32, f32))], t: f32) -> (f32, f32) {
    let i = points.iter().rposition(|(at, _)| *at <= t).unwrap_or(0).min(points.len() - 2);
    let get = |j: isize| points[j.clamp(0, points.len() as isize - 1) as usize];
    let (a, b, c, d) = (get(i as isize - 1), get(i as isize), get(i as isize + 1), get(i as isize + 2));
    let s = ramp(t, b.0, c.0);
    let axis = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (c - a) * s + (2.0 * a - 5.0 * b + 4.0 * c - d) * s * s + (3.0 * b - a - 3.0 * c + d) * s * s * s);
    (axis(a.1.0, b.1.0, c.1.0, d.1.0), axis(a.1.1, b.1.1, c.1.1, d.1.1))
}

fn take_off(k: usize) -> f32 {
    if k == 0 { 0.95 } else { begin(k) - 0.1 }
}

fn landing(k: usize) -> f32 {
    begin(k) + 0.56
}

/// Sur la bande : sa place dans le monde, l'origine étant le centre du mot.
fn along(t: f32) -> (f32, f32) {
    let Some(k) = (0..7).rev().find(|k| t >= take_off(*k)) else { return TITTLE };
    if t >= landing(k) {
        return on_card(k, perch(k, t));
    }
    let to = on_card(k, perch(k, landing(k)));
    let s = ramp(t, take_off(k), landing(k));
    if k == 0 {
        let s = lerp(soft(s), s * s * (2.0 - s), 0.5);
        return bezier([TITTLE, (TITTLE.0 - 620.0, TITTLE.1 - 520.0), (TITTLE.0 + 260.0, 660.0), to], s);
    }
    let from = on_card(k - 1, perch(k - 1, take_off(k)));
    let up = if k % 2 == 0 { -1.0 } else { 1.0 };
    let long = to.0 - from.0;
    bezier([from, (from.0 + long * 0.25, from.1 + up * 330.0), (to.0 - long * 0.35, to.1 + up * 300.0), to], in_out(s) * 0.5 + soft(s) * 0.5)
}

/// Les chiffres : ce qui suit chacun, et où se pose le point final.
const WORDS_OF: [&str; 2] = ["MB of memory", "% CPU at rest"];
const FIGURE_TEXT: (f32, f32) = (-170.0, 22.0);

fn full_stop(i: usize) -> (f32, f32) {
    (FIGURE_TEXT.0 + measure(WORDS_OF[i], 88.0, Semibold) + 34.0, FIGURE_TEXT.1 - 12.0)
}

const TRAY: (f32, f32) = (1772.0, 1052.5);

/// Après la bande : sa place à l'écran.
fn around(t: f32) -> (f32, f32) {
    let u = t - DESK;
    let from_mid = |(x, y): (f32, f32)| (x + MID.0, y + MID.1);
    if t < FIGURES {
        let start = from_mid({ let (x, y) = along(DESK); (x - camera(DESK), y) });
        let row = |r: f32| 16.0 + 186.3 * r + 85.0;
        let path = [(0.05, start), (0.5, (1180.0, 330.0)), (0.88, (1500.0, row(0.0))), (1.08, (1496.0, row(1.0))), (1.28, (1520.0, row(2.0))), (1.5, (1498.0, row(3.0))), (1.7, (1524.0, row(4.0))), (1.9, (1640.0, 968.0)), (2.12, TRAY), (9.0, TRAY)];
        return if u > 2.12 { TRAY } else { thread(&path, u) };
    }
    let (a, b) = (from_mid(full_stop(0)), from_mid(full_stop(1)));
    let last = from_mid(TITTLE);
    match t {
        _ if t < FIGURES + 1.7 => bezier([TRAY, (TRAY.0 - 160.0, 560.0), (a.0 + 240.0, a.1 - 420.0), a], in_out(ramp(t, FIGURES + 0.02, FIGURES + 0.85)) * 0.5 + soft(ramp(t, FIGURES + 0.02, FIGURES + 0.85)) * 0.5),
        _ if t < LAST => between(a, b, soft(ramp(t, FIGURES + 1.75, FIGURES + 2.05))),
        _ => bezier([b, (b.0 + 340.0, b.1 - 420.0), (last.0 + 420.0, last.1 - 330.0), last], soft(ramp(t, LAST, LAST + 0.9))),
    }
}

/// Sa place à l'écran à l'instant `t`, vue de la caméra de l'instant `now`.
fn firefly(t: f32, now: f32) -> (f32, f32) {
    if t < DESK {
        let (x, y) = along(t);
        (x - camera(now) + MID.0, y + MID.1)
    } else {
        around(t)
    }
}

/// Sa taille et la portée de sa lumière.
fn body(t: f32) -> (f32, f32) {
    // Chaque étape glisse vers la suivante en un cinquième de seconde.
    let mut now = (17.0, 210.0);
    let mut go = |at: f32, to: (f32, f32)| now = between(now, to, soft(ramp(t, at, at + 0.22)));
    for k in 0..7 {
        go(take_off(k), (12.0, 230.0));
        go(landing(k) - 0.15, (10.5, 150.0));
    }
    go(DESK, (12.0, 230.0));
    go(DESK + 1.95, (6.5, 60.0));
    go(FIGURES, (12.0, 230.0));
    go(FIGURES + 0.65, (12.0, 150.0));
    go(LAST + 0.7, (17.0, 210.0));
    now
}

// ------------------------------------------------------------------------ Le bureau

fn noise(x: f32, y: f32) -> f32 {
    let hash = |x: f32, y: f32| ((x * 127.1 + y * 311.7).sin() * 43758.547).rem_euclid(1.0);
    let (ix, iy, fx, fy) = (x.floor(), y.floor(), soft(x - x.floor()), soft(y - y.floor()));
    lerp(lerp(hash(ix, iy), hash(ix + 1.0, iy), fx), lerp(hash(ix, iy + 1.0), hash(ix + 1.0, iy + 1.0), fx), fy)
}

fn fractal(x: f32, y: f32) -> f32 {
    (0..5).map(|i| noise(x * 2f32.powi(i) + 17.0 * i as f32, y * 2f32.powi(i)) * 0.5f32.powi(i + 1)).sum()
}

/// Côté d'une case du fond d'écran.
const CELL: i32 = 4;
const COLS: i32 = 480;
const ROWS: i32 = 270;

/// Un lac entre des montagnes, en nuances de gris ; la trame en fait deux encres.
fn landscape() -> &'static [f32] {
    static LAND: OnceLock<Vec<f32>> = OnceLock::new();
    LAND.get_or_init(|| {
        (0..COLS * ROWS).map(|i| {
            let (x, y) = ((i % COLS) as f32, (i / COLS) as f32);
            let ridge = |base: f32, high: f32, wide: f32, seed: f32| base - high * (fractal(x / wide + seed, seed) * 2.0 - 0.8);
            let (sx, sy) = (150.0, 112.0);
            let sun = (x - sx).hypot(y - sy);
            let (far, middle, near) = (ridge(158.0, 58.0, 90.0, 3.7), ridge(182.0, 56.0, 62.0, 9.2), ridge(248.0, 30.0, 110.0, 21.0));
            let shade = |ridge: f32, seed: f32| 0.5 * (fractal(x / 14.0 + seed, (y - ridge) / 22.0 + x / 40.0) - 0.45);
            match () {
                _ if y > near => 0.05 + 0.10 * fractal(x / 5.0, y / 9.0) * clamp(1.0 - (y - near) / 20.0),
                _ if y > 196.0 => {
                    let ripple = 0.5 + 0.5 * (y * 1.9 + 3.0 * noise(x / 20.0, y / 3.0)).sin();
                    0.26 + 0.12 * noise(x / 30.0, y / 1.5) + 0.75 * (-((x - sx) / (14.0 + (y - 196.0) * 0.7)).powi(2)).exp() * ripple
                }
                _ if y > middle => 0.17 + shade(middle, 5.0) * 0.6 + 0.10 * clamp((y - middle) / 50.0),
                _ if y > far => 0.40 + shade(far, 1.0) * 0.8 + 0.16 * clamp((y - far) / 50.0),
                _ if sun < 27.0 => 1.0,
                _ => {
                    let cloud = clamp((fractal(x / 95.0, y / 13.0) - 0.5) * 3.2) * 0.32;
                    0.22 + 0.46 * (y / 165.0).powf(1.5) + 0.30 * (-(sun - 27.0) / 34.0).exp() + cloud
                }
            }
        }).collect()
    })
}

/// Seuil de la trame, de 0 à 1.
fn threshold(x: i32, y: i32) -> f32 {
    let mut v = 0;
    for bit in 0..3 {
        let (a, b) = (x >> bit & 1, y >> bit & 1);
        v |= ((a ^ b) << 1 | b) << (2 * (2 - bit));
    }
    (v as f32 + 0.5) / 64.0
}

const INK: u32 = 0x16235c;
const PAPER: u32 = 0xf0e2c4;

/// Le fond d'écran, plus ou moins éclairé en chaque point.
fn wallpaper(f: &mut Frame, power: f32, light: impl Fn(f32, f32) -> f32) {
    let (land, ink, paper) = (landscape(), blend(rgb(BACK), rgb(INK), power), rgb(PAPER));
    let on: Vec<bool> = (0..COLS * ROWS).map(|i| {
        let (cx, cy) = (i % COLS, i / COLS);
        land[i as usize] * light(cx as f32 * 4.0 + 2.0, cy as f32 * 4.0 + 2.0) > threshold(cx, cy)
    }).collect();
    let size = CELL as f32 * f.k;
    for y in 0..f.h {
        for x in 0..f.w {
            let (cx, cy) = (((x as f32 + 0.5) / size) as i32, ((y as f32 + 0.5) / size) as i32);
            f.px[(y * f.w + x) as usize] = if on[(cy.min(ROWS - 1) * COLS + cx.min(COLS - 1)) as usize] { paper } else { ink };
        }
    }
}

/// L'écran du bureau sans la barre des tâches, dans les mesures des cartes.
const SCREEN: (f32, f32) = (W / FAR, H / FAR - 48.0);
/// Les modules allumés d'origine.
const ALL: [bool; COUNT] = { let mut shown = [false; COUNT]; let mut c = 0; while c < EXTRA { shown[c] = true; c += 1; } shown };

fn places(layout: &Layout) -> Places {
    layout.arrange(ALL, layout::grid(SCREEN.0, SCREEN.1))
}

/// Coin d'une carte à l'écran.
fn corner(layout: &Layout, card: usize) -> (f32, f32) {
    places(layout)[card].map_or((0.0, 0.0), |p| layout.origin(p, (W, SCREEN.1 * FAR), FAR))
}

/// Heure où la luciole allume chaque carte du bureau.
fn lit_at(card: usize) -> f32 {
    DESK + match card { MUSIC => 0.86, CLOCK => 1.04, WEATHER => 1.12, NOTIFICATIONS => 1.46, GITHUB => 1.72, AI => 1.66, _ => 0.0 }
}

/// La fenêtre des paramètres : son coin à l'écran.
const WINDOW: (f32, f32) = (92.0, 96.0);
const GRAB: f32 = PLACE + 0.85;
const DROP: f32 = PLACE + 1.85;

struct Move {
    /// Milieu de la carte tenue dans la fenêtre, avant et après.
    from: (f32, f32),
    to: (f32, f32),
    after: Layout,
}

fn settings() -> Settings {
    Settings { city: Some(City { name: "Nantes".into(), region: String::new(), latitude: 0.0, longitude: 0.0 }), welcomed: true, lang: Some(Lang::English), ..Default::default() }
}

fn tiles(percent: u32) -> Vec<Canvas> {
    let small = panel::reduction(SCREEN);
    (0..COUNT).map(|card| still(card, Layout::default().places[card].wide, percent).shrink(small)).collect()
}

/// La vraie fenêtre, telle que Luciole la dessine.
fn window(p: &Panel, settings: &Settings, all: &[Canvas]) -> (Canvas, Vec<panel::Zone>) {
    let ais: States = std::array::from_fn(|_| State { usage: None, failure: Some(Failure::Missing) });
    set_scale(230);
    panel::view(p, &Facts { settings, card: None, all, seen: ALL, screen: SCREEN, agenda: &Agenda::Waiting, linked: [true; 2], ais: &ais, login: None, failed: [false; COUNT], version: &Version::Current, apps: None, tasks: &Default::default(), batteries: &[], today: 0 })
}

/// Les notifications passent de la quatrième rangée à la première.
fn planned() -> &'static Move {
    static MOVE: OnceLock<Move> = OnceLock::new();
    MOVE.get_or_init(|| {
        let (s, mut p) = (settings(), Panel { page: crate::panel::LAYOUT, ..Default::default() });
        let (_, zones) = window(&p, &s, &tiles(230));
        let middle = |card| {
            let inside: Vec<(i32, i32)> = (56..700).step_by(3).flat_map(|y| (200..1200).step_by(3).map(move |x| (x, y))).filter(|(x, y)| matches!(panel::hit(&zones, *x, *y), Some(Action::Tile(c)) if c == card)).collect();
            let n = inside.len() as f32;
            (inside.iter().map(|p| p.0 as f32).sum::<f32>() / n, inside.iter().map(|p| p.1 as f32).sum::<f32>() / n)
        };
        let (from, to) = (middle(NOTIFICATIONS), middle(MUSIC));
        let hold = (from.0 as i32 + 14, from.1 as i32 - 12);
        p.grab(NOTIFICATIONS, hold.0, hold.1, &s, SCREEN);
        p.pull(hold.0 + (to.0 - from.0) as i32, hold.1 + (to.1 - from.1) as i32);
        Move { from: (hold.0 as f32, hold.1 as f32), to: (hold.0 as f32 + to.0 - from.0, hold.1 as f32 + to.1 - from.1), after: p.dropped(&s, SCREEN) }
    })
}

// ------------------------------------------------------------------------ Les plans

/// Trame de points qui grossissent jusqu'à se rejoindre : `p` de 0 à 1.
fn halftone(x: f32, y: f32, cell: f32, p: f32, k: f32) -> f32 {
    if p >= 1.0 {
        return 1.0;
    }
    let near = |v: f32| (v / cell).round() * cell - v;
    if p <= 0.0 { 0.0 } else { clamp((p * cell * 0.76 - near(x).hypot(near(y))) * k + 0.5) }
}

/// Le champ de points, ses mots et la lumière de la luciole.
fn field(f: &mut Frame, now: f32, view: f32, strength: f32) {
    let (left, fly) = (camera(view) * if now < DESK { 1.0 } else { 0.0 }, firefly(now, view));
    let desk = now >= DESK && now < FIGURES + 0.6;
    let left = if desk && now < FIGURES { camera(DESK) } else { left };
    let (_, reach) = body(now);
    let trail: Vec<(f32, f32)> = (0..=22).map(|i| firefly((now - i as f32 * 0.024).max(0.0), view)).collect();
    let long: f32 = trail.windows(2).map(|w| (w[0].0 - w[1].0).hypot(w[0].1 - w[1].1)).sum();
    let first = ((left - MID.0) / G).floor() as i32;
    for row in -27..=27 {
        for col in first..first + 98 {
            let (wx, wy) = (col as f32 * G, row as f32 * G);
            let (x, y) = (wx - left + MID.0, wy + MID.1);
            let far = (x - fly.0).hypot(y - fly.1);
            if far < body(now).0 + 9.0 {
                continue;
            }
            let mut power = 0.85 * (-3.0 * (far / reach).powi(2)).exp();
            if long > 20.0 {
                for (i, pair) in trail.windows(2).enumerate() {
                    let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
                    let (dx, dy) = (bx - ax, by - ay);
                    let s = clamp(((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(0.01));
                    let d = (x - ax - s * dx).hypot(y - ay - s * dy);
                    power = power.max(0.8 * (1.0 - i as f32 / 22.0).powf(1.6) * (-(d / 13.0).powi(2)).exp());
                }
            }
            let word = if now < DESK && wx.abs() < 600.0 || now >= FIGURES { letters(now, wx, wy) } else { 0.0 };
            let power = power.min(1.0).max(word);
            let r = 1.5 + 6.7 * power;
            f.dot(x, y, r, blend(rgb(FAINT), rgb(ON), power.min(1.0)), strength);
        }
    }
}

/// La luciole elle-même, étirée par sa vitesse.
fn draw_firefly(f: &mut Frame, now: f32, view: f32) {
    f.stroke(firefly(now, view), firefly((now - 0.4 / FPS as f32).max(0.0), view), body(now).0, rgb(HOT), 1.0);
}

fn strip(f: &mut Frame, now: f32, view: f32, faces: &[(usize, Canvas)]) {
    field(f, now, view, 1.0);
    let left = camera(view);
    for (k, image) in faces {
        let (x, y) = spot(*k);
        let source = on_card(*k, perch(*k, landing(*k)));
        let at = (x - 155.0 * NEAR - left + MID.0, y - 74.0 * NEAR + MID.1);
        let zoom = f.k;
        // Un liseré, une fois la carte allumée : noir sur noir, elle se perdait.
        f.plate(at.0 - 2.0, at.1 - 2.0, 310.0 * NEAR + 4.0, 148.0 * NEAR + 4.0, 14.0 * NEAR + 2.0, rgb(0x232328), soft(ramp(now, begin(*k) + 0.8, begin(*k) + 1.15)));
        f.sprite(image, 310.0, at, NEAR, |sx, sy| {
            let (wx, wy) = (sx + left - MID.0, sy - MID.1);
            let (cx, cy) = ((wx / G).round() * G, (wy / G).round() * G);
            let wait = (cx - source.0).hypot(cy - source.1) / 2600.0;
            halftone(wx, wy, G, ramp(now, begin(*k) + 0.18 + wait, begin(*k) + 0.46 + wait), zoom)
        });
    }
    draw_firefly(f, now, view);
    // Le titre de la carte, fixe à l'écran.
    for (k, title) in TITLES.iter().enumerate() {
        let (from, to) = (begin(k) + 0.42, begin(k + 1) + 0.04);
        if now > from && now < to {
            f.title(title, (MID.0, 938.0), 46.0, Semibold, ON, 0.5, (now, from, to));
        }
    }
    if now < 2.2 {
        f.title(SLOGAN, (MID.0, 716.0), 44.0, Semibold, ON, 0.5, (now, -2.0, 1.35));
    }
}

/// Une phrase sur une plaque noire, comme une carte.
fn sign(f: &mut Frame, text: &str, (t, from, to): (f32, f32, f32)) {
    let alpha = soft(ramp(t, from, from + 0.2)) * (1.0 - soft(ramp(t, to - 0.2, to)));
    if alpha > 0.0 {
        let w = measure(text, 42.0, Semibold) + 72.0;
        f.plate(91.0, 861.0, w + 2.0, 94.0, 25.0, rgb(0x1d1d20), alpha);
        f.plate(92.0, 862.0, w, 92.0, 24.0, rgb(0x0a0a0b), alpha);
        f.title(text, (128.0, 923.0), 42.0, Semibold, ON, 0.0, (t, from + 0.06, to));
    }
}

fn desk(f: &mut Frame, t: f32) {
    let rise = soft(ramp(t, DESK + 0.05, DESK + 0.95));
    let fall = soft(ramp(t, FIGURES, FIGURES + 0.55));
    let fly = firefly(t, t);
    if rise < 1.0 {
        field(f, t, t, 1.0);
    }
    if rise > 0.0 && fall < 1.0 {
        // La lumière part de la carte, et s'éteint vers le bas de l'écran.
        let (_, reach) = body(t);
        let light = |x: f32, y: f32| {
            let come = ramp(rise * 1.7 - (x - MID.0).hypot(y - 520.0) / 1500.0, 0.0, 0.7);
            let go = 1.0 - ramp(fall * 1.9 - (x - TRAY.0).hypot(y - TRAY.1) / 2000.0, 0.0, 0.8);
            let near = if t < DESK + 2.2 { 0.45 * (-3.0 * ((x - fly.0).hypot(y - fly.1) / reach).powi(2)).exp() } else { 0.0 };
            come * go * (1.0 + near)
        };
        if rise < 1.0 {
            let mut above = Frame::new(W, H, f.k);
            wallpaper(&mut above, rise, light);
            let k = rise;
            f.px.iter_mut().zip(&above.px).for_each(|(p, q)| *p = blend(*p, *q, if q[0] > 200.0 { 1.0 } else { k }));
        } else {
            wallpaper(f, 1.0 - fall, light);
        }
    }

    // La barre des tâches.
    let bar = soft(ramp(t, DESK + 0.7, DESK + 1.1)) * (1.0 - fall);
    if bar > 0.0 {
        f.plate(-20.0, H - 48.0 * FAR, W + 40.0, 80.0, 0.0, rgb(0x0b0b10), 0.9 * bar);
        for i in 0..7 {
            f.plate(MID.0 - 166.0 + i as f32 * 48.0, H - 41.0, 28.0, 28.0, 8.0, rgb([0xd8d8de, 0x55555e, 0x8f8f96, 0x44444c, 0x6b6b73, 0x8f8f96, 0x44444c][i]), bar);
        }
        f.title("14:32", (1868.0 - measure("14:32", 18.0, Regular), 1059.0), 18.0, Regular, ON, 0.0, (t, DESK + 0.8, FIGURES + 0.3));
    }

    // Les cartes : l'agenda vient de la bande, les autres s'allument au passage de la luciole.
    let (before, plan) = (Layout::default(), planned());
    let shrink = in_out(ramp(t, DESK, DESK + 0.95)) * 0.6 + soft(ramp(t, DESK, DESK + 0.95)) * 0.4;
    for card in (0..EXTRA).filter(|_| t < FIGURES + 0.7) {
        let wide = before.places[card].wide;
        let slot = corner(&before, card);
        let units = if wide { 310.0 } else { 148.0 };
        if card == AGENDA && shrink < 1.0 {
            let (x, y) = spot(6);
            let near = (x - camera(DESK) + MID.0 - 155.0 * NEAR, y + MID.1 - 74.0 * NEAR);
            f.sprite(&still(AGENDA, true, 600), 310.0, between(near, slot, shrink), lerp(NEAR, FAR, shrink), |_, _| 1.0);
            continue;
        }
        // Après le lâcher, chacune glisse vers sa nouvelle place.
        let row = places(&before)[card].map_or(0, |p| p.row) as f32;
        let at = between(slot, corner(&plan.after, card), out(ramp(t, DROP + row * 0.03, DROP + 0.6 + row * 0.03)));
        let zoom = f.k;
        f.sprite(&still(card, wide, 230), units, at, FAR, |x, y| {
            let far = (x - at.0 + 40.0).hypot(y - at.1 - 85.0) / 1500.0;
            let come = if card == AGENDA { 1.0 } else { ramp(t, lit_at(card) + far, lit_at(card) + far + 0.22) };
            let go = ramp(t, FIGURES + 0.05 + (H - y) / 4200.0, FIGURES + 0.33 + (H - y) / 4200.0);
            halftone(x, y, 9.0, come * (1.0 - go), zoom)
        });
    }

    sign(f, "On your desktop, under your windows.", (t, DESK + 0.95, PLACE + 0.05));
    sign(f, "Drag the cards where you want them.", (t, PLACE + 0.25, FIGURES + 0.1));

    // La page « Disposition », avec une carte qu'on déplace.
    let shown = soft(ramp(t, PLACE + 0.05, PLACE + 0.3)) * (1.0 - soft(ramp(t, FIGURES - 0.12, FIGURES + 0.12)));
    if shown > 0.0 {
        let mut s = settings();
        let hand = between(plan.from, plan.to, in_out(ramp(t, GRAB + 0.12, DROP - 0.1)) * 0.5 + soft(ramp(t, GRAB + 0.12, DROP - 0.1)) * 0.5);
        let bow = (ramp(t, GRAB + 0.12, DROP - 0.1) * std::f32::consts::PI).sin() * -46.0;
        let mut p = Panel { page: crate::panel::LAYOUT, pick: NOTIFICATIONS, ..Default::default() };
        if t >= DROP {
            s.layout = plan.after.clone();
        } else if t >= GRAB {
            p.grab(NOTIFICATIONS, plan.from.0 as i32, plan.from.1 as i32, &s, SCREEN);
            p.pull((hand.0 + bow) as i32, hand.1 as i32);
        }
        let image = window(&p, &s, &tiles(230)).0;
        let at = (WINDOW.0, WINDOW.1 + 16.0 * (1.0 - shown));
        f.sprite(&image, image.w as f32, at, FAR, |_, _| shown);

        // La souris arrive, prend la carte, la pose, puis s'écarte.
        let rest = (plan.from.0 - 260.0, plan.from.1 + 190.0);
        let hand = if t < GRAB { between(rest, plan.from, soft(ramp(t, PLACE + 0.2, GRAB - 0.05))) } else if t < DROP { (hand.0 + bow, hand.1) } else { between(plan.to, (plan.to.0 - 90.0, plan.to.1 + 80.0), soft(ramp(t, DROP + 0.25, DROP + 0.9))) };
        pointer(f, (at.0 + hand.0 * FAR, at.1 + hand.1 * FAR), if (GRAB..DROP).contains(&t) { 1.45 } else { 1.65 }, shown);
    }
    draw_firefly(f, t, t);
}

/// La flèche de la souris.
fn pointer(f: &mut Frame, (x, y): (f32, f32), size: f32, alpha: f32) {
    let shape = [(0.0, 0.0), (0.0, 16.6), (3.9, 13.0), (6.5, 19.0), (9.2, 17.9), (6.7, 12.0), (12.0, 12.0)].map(|(u, v): (f32, f32)| (x + u * size, y + v * size));
    let k = f.k;
    let (xs, ys) = f.area(x - 4.0, y - 4.0, x + 13.0 * size + 4.0, y + 20.0 * size + 4.0);
    for py in ys {
        for px in xs.clone() {
            let (u, v) = ((px as f32 + 0.5) / k, (py as f32 + 0.5) / k);
            let (mut d, mut inside) = (f32::MAX, false);
            for i in 0..shape.len() {
                let ((ax, ay), (bx, by)) = (shape[i], shape[(i + 1) % shape.len()]);
                let (dx, dy) = (bx - ax, by - ay);
                let s = clamp(((u - ax) * dx + (v - ay) * dy) / (dx * dx + dy * dy));
                d = d.min((u - ax - s * dx).hypot(v - ay - s * dy));
                inside ^= (ay > v) != (by > v) && u < (bx - ax) * (v - ay) / (by - ay) + ax;
            }
            let d = if inside { -d } else { d };
            f.put(px, py, rgb(0x0a0a0b), clamp((2.2 - d) * k + 0.5) * alpha);
            f.put(px, py, rgb(0xffffff), clamp(-d * k + 0.5) * alpha);
        }
    }
}

/// Les chiffres, puis le mot et l'adresse.
fn figures(f: &mut Frame, t: f32) {
    field(f, t, t, 1.0);
    let at = (MID.0 + FIGURE_TEXT.0, MID.1 + FIGURE_TEXT.1);
    // Le halo s'arrête aux lettres : pas de points derrière la phrase.
    for (i, (from, to)) in [(FIGURES + 0.5, FIGURES + 1.9), (FIGURES + 1.85, LAST + 0.2)].into_iter().enumerate() {
        let shown = ramp(t, from, from + 0.3) * (1.0 - ramp(t, to - 0.1, to + 0.1));
        let right = ((at.0 + measure(WORDS_OF[i], 88.0, Semibold) - MID.0) / G + 0.5).floor() * G + G * 0.5 + MID.0;
        f.plate(at.0 - 8.0, at.1 - 90.0, right - at.0 + 8.0, 120.0, 0.0, rgb(BACK), shown);
    }
    f.title(WORDS_OF[0], at, 88.0, Semibold, ON, 0.0, (t, FIGURES + 0.5, FIGURES + 1.9));
    f.title(WORDS_OF[1], at, 88.0, Semibold, ON, 0.0, (t, FIGURES + 1.85, LAST + 0.2));
    f.title("Free and open source", (MID.0, 716.0), 44.0, Semibold, ON, 0.5, (t, LAST + 1.0, END + 9.0));
    f.title("github.com/h-campos/luciole", (MID.0, 778.0), 32.0, Regular, crate::draw::DIM, 0.5, (t, LAST + 1.2, END + 9.0));
    draw_firefly(f, t, t);
}

/// L'image à l'instant `t`. Quand la caméra file, elle est la moyenne de plusieurs instants.
fn picture(t: f32, k: f32) -> Frame {
    let mut f = Frame::new(W, H, k);
    if t >= FIGURES + 0.55 {
        figures(&mut f, t);
        return f;
    }
    if t >= DESK {
        if t >= FIGURES {
            // Le champ revient sous le bureau qui s'éteint.
            figures(&mut f, t);
            let mut above = Frame::new(W, H, k);
            desk(&mut above, t);
            let fall = soft(ramp(t, FIGURES, FIGURES + 0.55));
            f.px.iter_mut().zip(&above.px).for_each(|(p, q)| *p = blend(*q, *p, fall));
            draw_firefly(&mut f, t, t);
            return f;
        }
        desk(&mut f, t);
        return f;
    }
    let frame = 1.0 / FPS as f32;
    let faces: Vec<(usize, Canvas)> = (0..7).filter(|k| t > begin(*k) + 0.17 && (spot(*k).0 - camera(t)).abs() < MID.0 + 155.0 * NEAR + 60.0).map(|k| (k, face(ORDER[k], play(k, t), out(ramp(t, begin(k) + 0.6, begin(k) + 1.3)), true, 600))).collect();
    let speed = (camera(t) - camera(t - frame)).abs();
    let count = ((speed * 0.5 / 6.0).ceil() as i32).clamp(1, 14);
    if count == 1 {
        strip(&mut f, t, t, &faces);
        return f;
    }
    let mut sum = vec![[0.0f32; 3]; f.px.len()];
    for i in 0..count {
        f.px.fill(rgb(BACK));
        strip(&mut f, t, t - frame * 0.5 * i as f32 / count as f32, &faces);
        sum.iter_mut().zip(&f.px).for_each(|(s, p)| (0..3).for_each(|c| s[c] += p[c]));
    }
    f.px = sum.into_iter().map(|s| s.map(|v| v / count as f32)).collect();
    f
}

fn bytes(f: &Frame) -> Vec<u8> {
    f.px.iter().flat_map(|p| p.map(|v| (v + 0.5) as u8)).collect()
}

/// Dessine les images dans tous les fils disponibles sauf deux, et les rend dans l'ordre.
fn render(times: &[f32], k: f32, mut each: impl FnMut(usize, Vec<u8>)) {
    planned();
    let next = AtomicUsize::new(0);
    let (tx, rx) = sync_channel::<(usize, Vec<u8>)>(8);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(2).max(1) {
            let (tx, next) = (tx.clone(), &next);
            std::thread::Builder::new().stack_size(8 << 20).spawn_scoped(scope, move || {
                Lang::English.set();
                while let Some((i, t)) = Some(next.fetch_add(1, Relaxed)).and_then(|i| Some((i, *times.get(i)?))) {
                    _ = tx.send((i, bytes(&picture(t, k))));
                }
            }).unwrap();
        }
        drop(tx);
        let (mut waiting, mut wanted) = (BTreeMap::new(), 0);
        for (i, image) in rx {
            waiting.insert(i, image);
            while let Some(image) = waiting.remove(&wanted) {
                each(wanted, image);
                wanted += 1;
            }
        }
    });
}

fn number(name: &str, or: f32) -> f32 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or)
}

#[test]
#[ignore]
fn images() {
    Lang::English.set();
    let times: Vec<f32> = std::env::var("IMAGES").unwrap_or("0".into()).split_whitespace().map(|t| t.parse().unwrap()).collect();
    let k = number("TAILLE", 0.5);
    render(&times, k, |i, image| {
        let mut out = format!("P6 {} {} 255\n", (W * k).round(), (H * k).round()).into_bytes();
        out.extend(image);
        std::fs::write(format!("target/film-{i}.ppm"), out).unwrap();
    });
}

#[test]
#[ignore]
fn film() {
    Lang::English.set();
    let (k, from, to) = (number("TAILLE", 1.0), number("DE", 0.0), number("A", END));
    let times: Vec<f32> = ((from * FPS as f32) as usize..(to * FPS as f32) as usize).map(|i| i as f32 / FPS as f32).collect();
    let mut ffmpeg = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-r", "60", "-s", &format!("{}x{}", (W * k).round(), (H * k).round()), "-i", "-"])
        .args(["-vf", "scale=out_color_matrix=bt709:out_range=tv", "-c:v", "libx264", "-preset", "slow", "-crf", "17", "-pix_fmt", "yuv420p", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-movflags", "+faststart", &std::env::var("SORTIE").unwrap_or("target/film.mp4".into())])
        .stdin(Stdio::piped()).spawn().expect("ffmpeg");
    let mut pipe = ffmpeg.stdin.take().unwrap();
    render(&times, k, |_, image| pipe.write_all(&image).unwrap());
    drop(pipe);
    assert!(ffmpeg.wait().unwrap().success());
}

// ------------------------------------------------------------------------ La bannière

/// Le mot et sa luciole à gauche, le lac qui sort de la nuit à droite, une colonne de cartes par-dessus.
struct Poster {
    size: (f32, f32),
    /// Pas des points du mot, et la place du point du « i ».
    step: f32,
    tittle: (f32, f32),
    text: f32,
    /// Côté des cases du lac, et la place du soleil.
    cell: f32,
    sun: (f32, f32),
    zoom: f32,
    column: f32,
    rows: &'static [(f32, &'static [usize])],
    radius: f32,
}

/// Transparence d'une image aux coins arrondis.
fn rounded(f: &Frame, radius: f32) -> Vec<u8> {
    let (w, h, r) = (f.w as f32 / 2.0, f.h as f32 / 2.0, radius * f.k);
    (0..f.w * f.h).map(|i| {
        let (qx, qy) = (((i % f.w) as f32 + 0.5 - w).abs() - w + r, ((i / f.w) as f32 + 0.5 - h).abs() - h + r);
        (clamp(0.5 - (qx.max(qy).min(0.0) + qx.max(0.0).hypot(qy.max(0.0)) - r)) * 255.0) as u8
    }).collect()
}

fn poster(p: &Poster, k: f32) -> (Frame, Vec<u8>) {
    let (w, h) = p.size;
    let mut f = Frame::new(w, h, k);
    // Le lac, dont les cases s'allument de plus en plus vers la droite et vers le bas.
    let land = landscape();
    let small = p.step / G;
    let left = p.tittle.0 + (-27.0 * G - TITTLE.0) * small - 8.2 * small;
    let below = p.tittle.1 + (20.0 - TITTLE.1) * small;
    let right = left + measure(SLOGAN, p.text, Semibold).max(55.0 * p.step);
    let night = |x: f32, y: f32| {
        // Il fait nuit autour du mot et de la phrase, qui restent lisibles.
        let (dx, dy) = ((x - right).max(0.0), (y - below - p.text * 2.3).max(0.0));
        soft(ramp(dx.hypot(dy * 1.3), p.step, p.sun.0 - 78.0 - right)) * soft(ramp(x + (y - h * 0.5) * 0.9, right - w * 0.3, right + w * 0.06))
    };
    let grow = 1.5 * 640.0 / h;
    for row in 0..(h / p.cell).ceil() as i32 {
        for col in 0..(w / p.cell).ceil() as i32 {
            let (x, y) = ((col as f32 + 0.5) * p.cell, (row as f32 + 0.5) * p.cell);
            let (u, v) = (150.0 + (x - p.sun.0) * grow / 4.0, 112.0 + (y - p.sun.1) * grow / 4.0);
            let (u, v) = ((u.abs() as i32).min(COLS - 1), (v.abs() as i32).min(ROWS - 1));
            let light = night(x, y);
            let color = if land[(v * COLS + u) as usize] * light > threshold(col, row) { rgb(PAPER) } else { blend(rgb(BACK), rgb(INK), light) };
            let (xs, ys) = f.area(x - p.cell * 0.5 + 0.01, y - p.cell * 0.5 + 0.01, x + p.cell * 0.5 - 0.01, y + p.cell * 0.5 - 0.01);
            ys.for_each(|py| xs.clone().for_each(|px| f.put(px, py, color, 1.0)));
        }
    }
    // Le champ de points, qui s'efface devant le lac, et le mot.
    for row in -60..60 {
        for col in -80..160 {
            let (wx, wy) = (col as f32 * G, row as f32 * G);
            let (x, y) = (p.tittle.0 + (wx - TITTLE.0) * small, p.tittle.1 + (wy - TITTLE.1) * small);
            let far = (wx - TITTLE.0).hypot(wy - TITTLE.1);
            if far < 26.0 {
                continue;
            }
            let halo = 0.85 * (-3.0 * (far / 230.0).powi(2)).exp();
            let power = if in_word(wx, wy) { 1.0 } else { halo };
            f.dot(x, y, (1.5 + 6.7 * power) * small, blend(rgb(FAINT), rgb(ON), power), if power > 0.05 { 1.0 } else { 1.0 - ramp(night(x, y), 0.0, 0.3) });
        }
    }
    f.dot(p.tittle.0, p.tittle.1, 17.0 * small, rgb(HOT), 1.0);
    f.title(SLOGAN, (left, below + p.text * 2.1), p.text, Semibold, ON, 0.0, (9.0, 0.0, 99.0));
    let gap = 12.0 * p.zoom;
    for (y, cards) in p.rows {
        for (i, card) in cards.iter().enumerate() {
            let x = p.column + i as f32 * (149.0 * p.zoom + gap);
            f.sprite(&still(*card, cards.len() == 1, 600), if cards.len() == 1 { 310.0 } else { 149.0 }, (x, *y), p.zoom, |_, _| 1.0);
        }
    }
    let alpha = rounded(&f, p.radius);
    (f, alpha)
}

#[test]
#[ignore]
fn affiches() {
    Lang::English.set();
    let save = |name: &str, (f, alpha): (Frame, Vec<u8>)| {
        let mut out = format!("P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n", f.w, f.h).into_bytes();
        bytes(&f).chunks(3).zip(&alpha).for_each(|(rgb, a)| out.extend([rgb[0], rgb[1], rgb[2], *a]));
        std::fs::write(format!("target/{name}.pam"), out).unwrap();
    };
    save("banniere", poster(&Poster {
        size: (1920.0, 640.0), step: 13.5, tittle: (496.0, 214.0), text: 38.0, cell: 6.0, sun: (1180.0, 220.0),
        zoom: 1.24, column: 1484.0, rows: &[(34.0, &[MUSIC]), (232.0, &[CLOCK, WEATHER]), (430.0, &[AGENDA])], radius: 32.0,
    }, 1.0));
    save("partage", poster(&Poster {
        size: (1280.0, 640.0), step: 8.8, tittle: (316.0, 242.0), text: 25.0, cell: 5.0, sun: (798.0, 200.0),
        zoom: 1.12, column: 886.0, rows: &[(54.0, &[MUSIC]), (237.0, &[CLOCK, WEATHER]), (420.0, &[AGENDA])], radius: 0.0,
    }, 1.0));
    // Le bouton de téléchargement, à deux fois sa taille.
    let (label, w, h) = ("Download for Windows", 266.0, 52.0);
    let mut f = Frame::new(w, h, 2.0);
    f.px.fill(rgb(HOT));
    f.title(label, (w / 2.0, 32.5), 19.0, Semibold, 0x0b0b0c, 0.5, (9.0, 0.0, 99.0));
    let alpha = rounded(&f, 10.0);
    save("bouton", (f, alpha));
}
