//! Dessin logiciel des cartes : points, texte et formes simples dans un tampon BGRA prémultiplié.

use ab_glyph::{Font, FontRef, FontVec, Glyph, GlyphId, OutlinedGlyph, Point, PxScale};

use crate::shared::shared;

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
    /// Pas de logo connu : une petite fenêtre.
    #[default]
    Unknown,
    /// Dessiné pour Luciole, dans l'ordre de `LOGOS`.
    Known(usize),
    /// Tiré de l'icône de l'application.
    Icon(std::sync::Arc<[u8; 225]>),
}

impl Logo {
    pub fn of(name: &str) -> Self {
        let name = name.to_lowercase();
        ["discord", "slack", "teams"].iter().position(|known| name.contains(known)).map_or(Self::Unknown, Self::Known)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Weight {
    Regular,
    Semibold,
}

// Taille d'affichage choisie dans Windows, en pour cent : 100, 125, 150...
shared!(SCALE = 100);

/// Vrai si elle a changé : les images déjà faites ne sont plus à la bonne taille.
pub fn set_scale(percent: u32) -> bool {
    SCALE.replace(percent) != percent
}

pub fn scale() -> f32 {
    SCALE.get() as f32 / 100.0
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

/// Couleur moyenne d'un carré de la pochette.
fn average(cells: &[u32], x: i32, y: i32, side: i32) -> u32 {
    let mut sum = [0u32; 4];
    for (cx, cy) in (0..side * side).map(|i| (x + i % side, y + i / side)).filter(|(cx, cy)| *cx < 41 && *cy < 41) {
        let color = cells[(cy * 41 + cx) as usize];
        (0..3).for_each(|i| sum[i] += color >> (i * 8) & 255);
        sum[3] += 1;
    }
    (0..3).map(|i| (sum[i] / sum[3].max(1)) << (i * 8)).sum()
}

impl Canvas {
    /// Une carte vide : fond noir, liseré d'un pixel, coins transparents.
    pub fn card(w: i32, h: i32) -> Self {
        let scale = scale();
        let (pw, ph) = ((w as f32 * scale).round() as i32, (h as f32 * scale).round() as i32);
        let mut px = vec![0xff00_0000 | CARD; (pw * ph) as usize];
        let edge = (RADIUS * scale).ceil() as i32;
        for row in 0..ph {
            // Loin des bords, le fond est déjà le bon.
            let full = if (edge..ph - edge).contains(&row) && pw > edge * 2 { edge..pw - edge } else { pw..pw };
            for col in (0..full.start).chain(full.end..pw) {
                let d = rounded(col as f32 + 0.5, row as f32 + 0.5, 0.0, 0.0, pw as f32, ph as f32, RADIUS * scale);
                let alpha = (0.5 - d).clamp(0.0, 1.0);
                let c = mix(CARD, EDGE, (d + 1.5).clamp(0.0, 1.0));
                px[(row * pw + col) as usize] = if alpha > 0.0 { mix(0, c, alpha) | ((alpha * 255.0 + 0.5) as u32) << 24 } else { 0 };
            }
        }
        Self { w, scale, pw, ph, px }
    }

    /// Une feuille noire sans bord, pour les titres du film.
    #[cfg(test)]
    pub fn sheet(w: i32, h: i32) -> Self {
        let mut c = Self::card(w, h);
        c.px.fill(0xff00_0000);
        c
    }

    /// Mélange une couleur dans un vrai pixel.
    fn blend(&mut self, x: i32, y: i32, color: u32, cover: f32) {
        if cover > 0.0 && x >= 0 && y >= 0 && x < self.pw && y < self.ph {
            let p = &mut self.px[(y * self.pw + x) as usize];
            *p = *p & 0xff00_0000 | if cover >= 1.0 { color } else { mix(*p, color, cover) };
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
        // Entre les coins, une rangée est pleine d'un bord à l'autre : elle se remplit d'un coup.
        let flat = ((y + r) * k + 1.0).ceil() as i32..((y + h - r) * k - 1.0).floor() as i32;
        let full = ((x * k + 2.0).ceil() as i32).max(0)..(((x + w) * k - 2.0).floor() as i32).min(self.pw);
        for py in (y * k).floor() as i32..((y + h) * k).ceil() as i32 {
            let skip = flat.contains(&py) && (0..self.ph).contains(&py) && full.start < full.end;
            if skip {
                let line = (py * self.pw) as usize;
                self.px[line + full.start as usize..line + full.end as usize].iter_mut().for_each(|p| *p = *p & 0xff00_0000 | color);
            }
            let (from, to) = ((x * k).floor() as i32, ((x + w) * k).ceil() as i32);
            let (left, right) = if skip { (full.start, full.end) } else { (to, to) };
            for px in (from..left).chain(right..to) {
                let inside = |dx: f32, dy: f32| rounded((px as f32 + dx) / k, (py as f32 + dy) / k, x, y, w, h, r);
                // Loin du bord, tout le pixel est dedans : inutile de l'échantillonner.
                let hits = if inside(0.5, 0.5) * k < -1.0 { 16 } else { (0..16).filter(|i| inside((i % 4) as f32 / 4.0 + 0.125, (i / 4) as f32 / 4.0 + 0.125) <= 0.0).count() };
                self.blend(px, py, color, hits as f32 / 16.0);
            }
        }
    }

    /// Contour d'un pixel et demi.
    pub fn outline(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        let k = self.scale;
        for py in ((y - 1.0) * k).floor() as i32..((y + h + 1.0) * k).ceil() as i32 {
            for px in ((x - 1.0) * k).floor() as i32..((x + w + 1.0) * k).ceil() as i32 {
                let far = |dx: f32, dy: f32| rounded((px as f32 + dx) / k, (py as f32 + dy) / k, x, y, w, h, r).abs();
                // Loin du trait, inutile d'échantillonner le pixel.
                if (far(0.5, 0.5) - 0.75) * k < 1.0 {
                    let hits = (0..16).filter(|i| far((i % 4) as f32 / 4.0 + 0.125, (i / 4) as f32 / 4.0 + 0.125) <= 0.75).count();
                    self.blend(px, py, color, hits as f32 / 16.0);
                }
            }
        }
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

    /// La même image en plus petit, chaque pixel étant la moyenne de ceux qu'il remplace.
    pub fn shrink(&self, k: f32) -> Self {
        let small = |v: i32| ((v as f32 * k).round() as i32).max(1);
        let (pw, ph) = (small(self.pw), small(self.ph));
        let mut px = Vec::with_capacity((pw * ph) as usize);
        for i in 0..pw * ph {
            let range = |at: i32, small: i32, full: i32| (at * full / small)..((at + 1) * full / small).max(at * full / small + 1);
            let (mut sum, mut n) = ([0u32; 4], 0);
            for y in range(i / pw, ph, self.ph) {
                for x in range(i % pw, pw, self.pw) {
                    let p = self.px[(y * self.pw + x) as usize];
                    (0..4).for_each(|c| sum[c] += p >> (c * 8) & 255);
                    n += 1;
                }
            }
            px.push((0..4).map(|c| (sum[c] / n) << (c * 8)).sum());
        }
        Self { w: small(self.w), scale: self.scale, pw, ph, px }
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
            Logo::Unknown => None,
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
            // Application sans logo connu : une petite fenêtre.
            None => {
                let (x, y) = (x as f32, y as f32);
                self.outline(x + 1.5, y + 2.0, 12.0, 11.0, 3.0, color);
                self.rect(x + 1.5, y + 4.6, 12.0, 1.5, color);
            }
        }
    }

    /// Pochette en panneau de points : `n` x `n` cellules de 2 px tous les 3 px, coins arrondis. L'image, elle, en compte 41 x 41.
    pub fn cover(&mut self, x: i32, y: i32, n: i32, cells: Option<&[u32]>) {
        let size = (n * 3 - 1) as f32;
        self.pill(x as f32, y as f32, size, size, INNER, 0x101012);
        let Some(cells) = cells else {
            let dots = n * 3 / 6;
            let middle = (dots - 1) as f32 / 2.0;
            for i in 0..dots * dots {
                let (cx, cy) = (i % dots, i / dots);
                let d = (cx as f32 - middle).hypot(cy as f32 - middle) / middle;
                let (r, c) = if d < 0.95 && d > 0.21 { (1.3, 0x4a4a51) } else { (0.7, OFF) };
                self.disc((x + 4 + cx * 6) as f32, (y + 4 + cy * 6) as f32, r, c);
            }
            return;
        };
        let k = self.scale;
        for i in 0..n * n {
            let (col, row) = (i % n, i / n);
            let color = if n == 41 { cells[i as usize] } else { average(cells, col * 41 / n, row * 41 / n, 41 / n + 1) };
            let (left, top) = ((x + col * 3) as f32 * k, (y + row * 3) as f32 * k);
            // Part du pixel `p` couverte par une cellule de deux px qui commence en `from`.
            let part = |p: i32, from: f32| ((p + 1) as f32).min(from + 2.0 * k) - (p as f32).max(from);
            for py in top.floor() as i32..(top + 2.0 * k).ceil() as i32 {
                for px in left.floor() as i32..(left + 2.0 * k).ceil() as i32 {
                    let d = k * rounded((px as f32 + 0.5) / k, (py as f32 + 0.5) / k, x as f32, y as f32, size, size, INNER);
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
                None if ch == '.' => ([0, 0, 0, 0, 0, 0, 1], 1),
                None if ch == ',' => ([0, 0, 0, 0, 0, 1, 2], 2),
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
            #[cfg(test)]
            CUT.with_borrow_mut(|cut| cut.push(s.to_owned()));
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

// Textes coupés faute de place depuis le début du test.
#[cfg(test)]
thread_local!(pub static CUT: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) });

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
