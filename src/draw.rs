//! Dessin logiciel des cartes : points, texte et formes simples dans un tampon BGRA prémultiplié.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use ab_glyph::{Font, FontRef, FontVec, Glyph, GlyphId, OutlinedGlyph, Point, PxScale};

pub const ON: u32 = 0xf4f4f5;
pub const DIM: u32 = 0x8f8f96;
pub const OFF: u32 = 0x2f2f34;
pub const HOT: u32 = 0xff4b2b;
const CARD: u32 = 0x0a0a0b;
const EDGE: u32 = 0x1d1d20;
const RADIUS: f32 = 14.0;
/// Arrondi des éléments posés contre le bord, à 13 px : pochette et volume.
pub const INNER: f32 = 6.0;

/// Discord, Slack et Teams : trois images de 15 x 15 en niveaux d'opacité.
static LOGOS: &[u8] = include_bytes!("../assets/logos.bin");
static REGULAR: &[u8] = include_bytes!("../assets/geist-400.ttf");
static SEMIBOLD: &[u8] = include_bytes!("../assets/geist-600.ttf");

/// Polices système essayées dans l'ordre quand Geist n'a pas le caractère (cyrillique, japonais, emoji...).
const FALLBACK: [&str; 6] = ["segoeui.ttf", "seguisym.ttf", "YuGothM.ttc", "msyh.ttc", "malgun.ttf", "seguiemj.ttf"];

/// Logo d'une application, en 15 x 15 points.
#[derive(Clone, Default, PartialEq, Debug)]
pub enum Logo {
    /// Pas de logo connu : un petit carré de points.
    #[default]
    Dots,
    /// Dessiné pour Luciole, dans l'ordre de `LOGOS`.
    Known(usize),
    /// Tiré de l'icône de l'application.
    Icon(std::sync::Arc<[u8; 225]>),
}

impl Logo {
    pub fn of(name: &str) -> Self {
        let name = name.to_lowercase();
        ["discord", "slack", "teams"].iter().position(|known| name.contains(known)).map_or(Self::Dots, Self::Known)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Weight {
    Regular,
    Semibold,
}

/// Taille d'affichage choisie dans Windows, en pour cent : 100, 125, 150...
static SCALE: AtomicU32 = AtomicU32::new(100);

/// Vrai si elle a changé : les images déjà faites ne sont plus à la bonne taille.
pub fn set_scale(percent: u32) -> bool {
    SCALE.swap(percent, Relaxed) != percent
}

pub fn scale() -> f32 {
    SCALE.load(Relaxed) as f32 / 100.0
}

/// Tout se dessine dans les dimensions d'un écran à 100 % ; seul le tampon connaît les vrais pixels.
#[derive(Clone)]
pub struct Canvas {
    pub w: i32,
    scale: f32,
    /// Dimensions réelles du tampon.
    pub pw: i32,
    pub ph: i32,
    pub px: Vec<u32>,
}

/// Distance signée au bord d'un rectangle arrondi (négative à l'intérieur).
fn rounded(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let qx = (px - x - w / 2.0).abs() - w / 2.0 + r;
    let qy = (py - y - h / 2.0).abs() - h / 2.0 + r;
    qx.max(qy).min(0.0) + qx.max(0.0).hypot(qy.max(0.0)) - r
}

pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| {
        let (x, y) = ((a >> s & 255) as f32, (b >> s & 255) as f32);
        ((x + (y - x) * t + 0.5) as u32) << s
    };
    ch(16) | ch(8) | ch(0)
}

impl Canvas {
    /// Une carte vide : fond noir, liseré d'un pixel, coins transparents.
    pub fn card(w: i32, h: i32) -> Self {
        let scale = scale();
        let (pw, ph) = ((w as f32 * scale).round() as i32, (h as f32 * scale).round() as i32);
        let mut px = vec![0xff00_0000 | CARD; (pw * ph) as usize];
        for (i, p) in px.iter_mut().enumerate() {
            let (x, y) = ((i as i32 % pw) as f32 + 0.5, (i as i32 / pw) as f32 + 0.5);
            // Loin des bords, le fond est déjà le bon.
            if x.min(pw as f32 - x).min(y).min(ph as f32 - y) > RADIUS * scale {
                continue;
            }
            *p = 0;
            let d = rounded(x, y, 0.0, 0.0, pw as f32, ph as f32, RADIUS * scale);
            let alpha = (0.5 - d).clamp(0.0, 1.0);
            if alpha > 0.0 {
                let c = mix(CARD, EDGE, (d + 1.5).clamp(0.0, 1.0));
                *p = mix(0, c, alpha) | ((alpha * 255.0 + 0.5) as u32) << 24;
            }
        }
        Self { w, scale, pw, ph, px }
    }

    /// Mélange une couleur dans un vrai pixel.
    fn blend(&mut self, x: i32, y: i32, color: u32, cover: f32) {
        if cover > 0.0 && x >= 0 && y >= 0 && x < self.pw && y < self.ph {
            let p = &mut self.px[(y * self.pw + x) as usize];
            *p = *p & 0xff00_0000 | mix(*p, color, cover.min(1.0));
        }
    }

    /// Remplit toute forme décrite par `inside`, avec 16 échantillons par pixel.
    fn fill(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: u32, inside: impl Fn(f32, f32) -> bool) {
        let k = self.scale;
        for y in (y0 * k).floor() as i32..(y1 * k).ceil() as i32 {
            for x in (x0 * k).floor() as i32..(x1 * k).ceil() as i32 {
                let hits = (0..16).filter(|i| inside((x as f32 + (i % 4) as f32 / 4.0 + 0.125) / k, (y as f32 + (i / 4) as f32 / 4.0 + 0.125) / k)).count();
                self.blend(x, y, color, hits as f32 / 16.0);
            }
        }
    }

    pub fn disc(&mut self, cx: f32, cy: f32, r: f32, color: u32) {
        self.fill(cx - r, cy - r, cx + r, cy + r, color, |x, y| (x - cx).powi(2) + (y - cy).powi(2) <= r * r);
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        self.fill(x, y, x + w, y + h, color, |px, py| px >= x && px < x + w && py >= y && py < y + h);
    }

    /// Triangle à base verticale en `x`, pointe en `x + w` (`w` négatif : pointe à gauche).
    pub fn triangle(&mut self, x: f32, cy: f32, w: f32, half: f32, color: u32) {
        self.fill(x.min(x + w), cy - half, x.max(x + w), cy + half, color, |px, py| {
            let t = (px - x) / w;
            (0.0..=1.0).contains(&t) && (py - cy).abs() <= half * (1.0 - t)
        });
    }

    pub fn pill(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        let k = self.scale;
        for py in (y * k).floor() as i32..((y + h) * k).ceil() as i32 {
            for px in (x * k).floor() as i32..((x + w) * k).ceil() as i32 {
                let inside = |dx: f32, dy: f32| rounded((px as f32 + dx) / k, (py as f32 + dy) / k, x, y, w, h, r);
                // Loin du bord, tout le pixel est dedans : inutile de l'échantillonner.
                let hits = if inside(0.5, 0.5) * k < -1.0 { 16 } else { (0..16).filter(|i| inside((i % 4) as f32 / 4.0 + 0.125, (i / 4) as f32 / 4.0 + 0.125) <= 0.0).count() };
                self.blend(px, py, color, hits as f32 / 16.0);
            }
        }
    }

    /// Contour d'un pixel et demi.
    pub fn outline(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        self.fill(x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0, color, |px, py| rounded(px, py, x, y, w, h, r).abs() <= 0.75);
    }

    /// Pose une image par-dessus, plus ou moins estompée.
    pub fn paste(&mut self, image: &Canvas, x: i32, y: i32, strength: f32) {
        let (x, y) = ((x as f32 * self.scale).round() as i32, (y as f32 * self.scale).round() as i32);
        for (i, &p) in image.px.iter().enumerate() {
            let (px, py, alpha) = (x + i as i32 % image.pw, y + i as i32 / image.pw, (p >> 24) as f32 / 255.0);
            // Un pixel plein se recopie tel quel.
            if alpha * strength >= 1.0 && px >= 0 && py >= 0 && px < self.pw && py < self.ph {
                let to = &mut self.px[(py * self.pw + px) as usize];
                *to = *to & 0xff00_0000 | p & 0xff_ffff;
                continue;
            }
            if alpha > 0.0 {
                // Les couleurs sont prémultipliées : on retrouve la teinte pleine avant de mélanger.
                let ch = |s: u32| (((p >> s & 255) as f32 / alpha).min(255.0) as u32) << s;
                self.blend(px, py, ch(16) | ch(8) | ch(0), alpha * strength);
            }
        }
    }

    /// Haut-parleur de 14 px dont le coin haut gauche est en (`x`, `y`).
    pub fn speaker(&mut self, x: f32, y: f32, color: u32) {
        self.fill(x, y, x + 14.0, y + 14.0, color, |px, py| {
            let (u, v) = (px - x, (py - y - 7.0).abs());
            let body = (1.0..=7.0).contains(&u) && v <= if u < 3.5 { 2.0 } else { 2.0 + (u - 3.5) * 3.0 / 3.5 };
            let d = (u - 6.4).hypot(v);
            let wave = u > 8.4 && v < (u - 6.4) * 1.15 && ((d - 3.6).abs() < 0.65 || (d - 6.2).abs() < 0.65);
            body || wave
        });
    }

    pub fn logo(&mut self, logo: &Logo, x: i32, y: i32, color: u32) {
        let mask = match logo {
            Logo::Known(n) => Some(&LOGOS[n * 225..][..225]),
            Logo::Icon(mask) => Some(&mask[..]),
            Logo::Dots => None,
        };
        match mask {
            Some(mask) => {
                let dot = |c: i32, r: i32| if (0..15).contains(&c) && (0..15).contains(&r) { mask[(r * 15 + c) as usize] as f32 / 255.0 } else { 0.0 };
                let (k, side) = (self.scale, (15.0 * self.scale).ceil() as i32);
                let (left, top) = ((x as f32 * k).round() as i32, (y as f32 * k).round() as i32);
                for i in 0..side * side {
                    // Moyenne des quatre points voisins ; à 100 %, on tombe pile sur l'un d'eux.
                    let (u, v) = (((i % side) as f32 + 0.5) / k - 0.5, ((i / side) as f32 + 0.5) / k - 0.5);
                    let (c, r, fx, fy) = (u.floor() as i32, v.floor() as i32, u - u.floor(), v - v.floor());
                    let line = |r| dot(c, r) * (1.0 - fx) + dot(c + 1, r) * fx;
                    self.blend(left + i % side, top + i / side, color, line(r) * (1.0 - fy) + line(r + 1) * fy);
                }
            }
            // Application sans logo connu : un petit carré de points.
            None => (0..9).for_each(|i| self.disc((x + 3 + i % 3 * 5) as f32 - 0.5, (y + 3 + i / 3 * 5) as f32 - 0.5, 1.6, color)),
        }
    }

    /// Pochette en panneau de points : 41 x 41 cellules de 2 px tous les 3 px, coins arrondis.
    pub fn cover(&mut self, x: i32, y: i32, cells: Option<&[u32]>) {
        self.pill(x as f32, y as f32, 122.0, 122.0, INNER, 0x101012);
        let Some(cells) = cells else {
            for i in 0..400 {
                let (cx, cy) = (i % 20, i / 20);
                let d = (cx as f32 - 9.5).hypot(cy as f32 - 9.5);
                let (r, c) = if d < 9.0 && d > 2.0 { (1.3, 0x4a4a51) } else { (0.7, OFF) };
                self.disc((x + 4 + cx * 6) as f32, (y + 4 + cy * 6) as f32, r, c);
            }
            return;
        };
        let k = self.scale;
        for (i, &color) in cells.iter().enumerate() {
            let (left, top) = ((x + i as i32 % 41 * 3) as f32 * k, (y + i as i32 / 41 * 3) as f32 * k);
            // Part du pixel `p` couverte par une cellule de deux px qui commence en `from`.
            let part = |p: i32, from: f32| ((p + 1) as f32).min(from + 2.0 * k) - (p as f32).max(from);
            for py in top.floor() as i32..(top + 2.0 * k).ceil() as i32 {
                for px in left.floor() as i32..(left + 2.0 * k).ceil() as i32 {
                    let d = k * rounded((px as f32 + 0.5) / k, (py as f32 + 0.5) / k, x as f32, y as f32, 122.0, 122.0, INNER);
                    self.blend(px, py, color, part(px, left) * part(py, top) * (0.5 - d).clamp(0.0, 1.0));
                }
            }
        }
    }

    /// Chiffres en matrice 5 x 7 : un carré de `dot` px tous les `step` px.
    pub fn digits(&mut self, s: &str, x: i32, y: i32, step: i32, dot: i32, color: u32) {
        const FONT: [[u8; 7]; 10] = [
            [14, 17, 19, 21, 25, 17, 14], [4, 12, 4, 4, 4, 4, 14], [14, 17, 1, 6, 8, 16, 31], [30, 1, 1, 14, 1, 1, 30], [2, 6, 10, 18, 31, 2, 2],
            [31, 16, 30, 1, 1, 17, 14], [6, 8, 16, 30, 17, 17, 14], [31, 1, 2, 4, 4, 8, 8], [14, 17, 17, 14, 17, 17, 14], [14, 17, 17, 15, 1, 2, 12],
        ];
        let mut x = x;
        for ch in s.chars() {
            let (rows, cols): ([u8; 7], i32) = match ch.to_digit(10) {
                Some(d) => (FONT[d as usize], 5),
                None if ch == '-' => ([0, 0, 0, 7, 0, 0, 0], 3),
                None if ch == '°' => ([3, 3, 0, 0, 0, 0, 0], 2),
                None => ([0, 0, 1, 0, 1, 0, 0], 1), // deux-points
            };
            for (r, bits) in rows.iter().enumerate() {
                for c in (0..cols).filter(|c| bits >> (cols - 1 - c) & 1 == 1) {
                    self.rect((x + c * step) as f32, (y + r as i32 * step) as f32, dot as f32, dot as f32, color);
                }
            }
            x += (cols + 1) * step;
        }
    }

    /// Texte sur une ligne, coupé par « … » au-delà de `max` px. `anchor` : 0 gauche, 0.5 centre, 1 droite.
    pub fn text(&mut self, s: &str, x: f32, baseline: f32, size: f32, weight: Weight, color: u32, anchor: f32, max: f32) {
        let mut fonts = Fonts::new(weight);
        let mut run: Vec<(usize, GlyphId, f32)> = Vec::new();
        let mut width = 0.0;
        for ch in s.chars().filter(|c| !c.is_control() && !('\u{fe00}'..='\u{fe0f}').contains(c) && *c != '\u{200d}') {
            let (font, id) = fonts.find(ch);
            run.push((font, id, width));
            width += fonts.advance(font, id, size);
        }
        if width > max {
            let (font, id) = fonts.find('…');
            let dots = fonts.advance(font, id, size);
            while run.last().is_some_and(|g| g.2 + fonts.advance(g.0, g.1, size) + dots > max) {
                run.pop();
            }
            let end = run.last().map_or(0.0, |g| g.2 + fonts.advance(g.0, g.1, size));
            run.push((font, id, end));
            width = end + dots;
        }
        let left = x - width * anchor;
        for (font, id, at) in run {
            let k = self.scale;
            let glyph = id.with_scale_and_position(fonts.scale(font, size * k), Point { x: (left + at) * k, y: baseline * k });
            if let Some(shape) = fonts.outline(font, glyph) {
                let b = shape.px_bounds();
                // Léger renfort : le texte clair sur fond noir paraît sinon plus maigre que dans un navigateur.
                shape.draw(|gx, gy, c| self.blend(b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32, color, c.min(1.0).powf(0.8)));
            }
        }
    }
}

pub fn measure(s: &str, size: f32, weight: Weight) -> f32 {
    let mut fonts = Fonts::new(weight);
    s.chars().map(|ch| { let (font, id) = fonts.find(ch); fonts.advance(font, id, size) }).sum()
}

/// Coupe un texte trop long en deux lignes, au dernier espace qui tient dans `max` px.
pub fn wrap(s: &str, size: f32, weight: Weight, max: f32) -> (&str, &str) {
    let mut fonts = Fonts::new(weight);
    let (mut width, mut cut) = (0.0, None);
    for (i, ch) in s.char_indices() {
        // Un guillemet ou un signe double reste avec son mot.
        let tied = s[..i].ends_with('«') || s[i..].trim_start().starts_with(['»', '?', ':', ';', '!']);
        if ch == ' ' && !tied && width <= max {
            cut = Some(i);
        }
        let (font, id) = fonts.find(ch);
        width += fonts.advance(font, id, size);
    }
    match cut {
        Some(i) if width > max => (&s[..i], &s[i + 1..]),
        _ => (s, ""),
    }
}

/// Geist d'abord, puis les polices système, lues seulement si un caractère manque et libérées après le rendu.
struct Fonts {
    main: FontRef<'static>,
    extra: Vec<FontVec>,
    next: usize,
}

impl Fonts {
    fn new(weight: Weight) -> Self {
        let bytes = if weight == Weight::Regular { REGULAR } else { SEMIBOLD };
        Self { main: FontRef::try_from_slice(bytes).expect("police embarquée"), extra: Vec::new(), next: 0 }
    }

    fn find(&mut self, ch: char) -> (usize, GlyphId) {
        let id = self.main.glyph_id(ch);
        if id.0 != 0 {
            return (0, id);
        }
        let mut i = 0;
        loop {
            while i >= self.extra.len() {
                let Some(name) = FALLBACK.get(self.next) else { return (0, GlyphId(0)) };
                self.next += 1;
                if let Some(font) = std::fs::read(format!("C:\\Windows\\Fonts\\{name}")).ok().and_then(|b| FontVec::try_from_vec_and_index(b, 0).ok()) {
                    self.extra.push(font);
                }
            }
            let id = self.extra[i].glyph_id(ch);
            if id.0 != 0 {
                return (i + 1, id);
            }
            i += 1;
        }
    }

    fn get(&self, font: usize) -> &dyn Font {
        if font == 0 { &self.main } else { &self.extra[font - 1] }
    }

    fn outline(&self, font: usize, glyph: Glyph) -> Option<OutlinedGlyph> {
        if font == 0 { self.main.outline_glyph(glyph) } else { self.extra[font - 1].outline_glyph(glyph) }
    }

    /// ab_glyph exprime l'échelle en hauteur de ligne ; on convertit depuis une taille CSS (cadratin).
    fn scale(&self, font: usize, size: f32) -> PxScale {
        let f = self.get(font);
        PxScale::from(size * f.height_unscaled() / f.units_per_em().unwrap_or(1000.0))
    }

    fn advance(&self, font: usize, id: GlyphId, size: f32) -> f32 {
        let f = self.get(font);
        f.h_advance_unscaled(id) * size / f.units_per_em().unwrap_or(1000.0)
    }
}
