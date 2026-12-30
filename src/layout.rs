//! Place des cartes sur le bureau : une grille de cases, comptées depuis le coin de l'écran où vit Luciole.

use std::array::from_fn;

use crate::settings::{NAMES, card};
use crate::{COUNT, MARGIN, STEP};

/// Case d'une carte ; `col` et `row` s'éloignent du coin choisi.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place {
    pub col: i32,
    pub row: i32,
    /// Deux colonnes au lieu d'une.
    pub wide: bool,
}

/// Colonnes et rangées qui tiennent sur l'écran.
pub type Grid = (i32, i32);
pub type Places = [Option<Place>; COUNT];
type Shown = [bool; COUNT];

#[derive(Clone, PartialEq, Debug)]
pub struct Layout {
    pub left: bool,
    pub bottom: bool,
    pub places: [Place; COUNT],
}

impl Default for Layout {
    fn default() -> Self {
        let at = |col, row, wide| Place { col, row, wide };
        Self { left: false, bottom: false, places: [at(0, 0, true), at(1, 1, false), at(0, 1, false), at(0, 2, true), at(0, 3, true), at(1, 4, false), at(0, 4, false), at(1, 5, false), at(0, 6, true), at(0, 7, true), at(0, 5, false), at(0, 8, true)] }
    }
}

impl Place {
    pub fn span(self) -> i32 {
        1 + i32::from(self.wide)
    }

    fn across(self, other: Self) -> bool {
        self.col < other.col + other.span() && other.col < self.col + self.span()
    }

    fn covers(self, other: Self) -> bool {
        self.row == other.row && self.across(other)
    }

    /// Se touchent, côte à côte ou l'une au-dessus de l'autre.
    fn near(self, other: Self) -> bool {
        let beside = self.col == other.col + other.span() || other.col == self.col + self.span();
        self.across(other) && (self.row - other.row).abs() <= 1 || beside && self.row == other.row
    }

    fn inside(self, (cols, rows): Grid) -> bool {
        self.col >= 0 && self.row >= 0 && self.col + self.span() <= cols && self.row < rows
    }
}

pub fn grid(width: f32, height: f32) -> Grid {
    let count = |size: f32| (((size - MARGIN as f32) / STEP as f32) as i32).max(1);
    (count(width), count(height))
}

fn free(places: &Places, place: Place) -> bool {
    !places.iter().flatten().any(|p| p.covers(place))
}

/// Personne ne se recouvre ni ne sort de l'écran.
fn sound(places: &Places, grid: Grid) -> bool {
    (0..COUNT).all(|c| places[c].is_none_or(|p| p.inside(grid) && !places[..c].iter().flatten().any(|o| o.covers(p))))
}

/// Une carte hors de l'écran, ou sur une autre, va dans la première case libre à partir du coin, par blocs de deux colonnes.
fn fit(places: Places, grid: Grid) -> Places {
    let mut order: Vec<(usize, Place)> = (0..COUNT).filter_map(|c| Some((c, places[c]?))).collect();
    order.sort_by_key(|(_, p)| (p.row, p.col));
    let mut done = [None; COUNT];
    order.retain(|&(card, place)| {
        let good = place.inside(grid) && free(&done, place);
        if good {
            done[card] = Some(place);
        }
        !good
    });
    for (card, place) in order {
        let spots = (0..grid.0).step_by(2).flat_map(|block| (0..grid.1).flat_map(move |row| [(block, row), (block + 1, row)]));
        done[card] = spots.map(|(col, row)| Place { col, row, ..place }).find(|p| p.inside(grid) && free(&done, *p));
    }
    done
}

/// Pose `card` en `to` et repousse, rangée par rangée, celles qu'elle recouvre.
fn push(places: &Places, card: usize, to: Place) -> Places {
    let mut order: Vec<(usize, Place)> = (0..COUNT).filter(|c| *c != card).filter_map(|c| Some((c, places[c]?))).collect();
    order.sort_by_key(|(_, p)| (p.row, p.col));
    let mut done = [None; COUNT];
    done[card] = Some(to);
    for (c, mut place) in order {
        while !free(&done, place) {
            place.row += 1;
        }
        done[c] = Some(place);
    }
    done
}

/// Numéro de groupe de chaque place : celles qui se touchent, de proche en proche, ont le même.
fn groups(all: &[Option<Place>; COUNT + 1]) -> [usize; COUNT + 1] {
    let mut group: [usize; COUNT + 1] = from_fn(|c| c);
    for a in 0..=COUNT {
        for b in 0..a {
            if all[a].zip(all[b]).is_some_and(|(p, q)| p.near(q)) {
                let (from, to) = (group[a], group[b]);
                group.iter_mut().filter(|g| **g == from).for_each(|g| *g = to);
            }
        }
    }
    group
}

/// Resserre vers le coin chaque groupe de cartes qui se touchent, là où il en manque une. Une carte par place, `true` si elle
/// se voit ; la dernière entrée est le trou laissé par `moved`, la carte qu'on vient de déplacer.
fn close(all: &[Option<(Place, bool)>; COUNT + 1], moved: Option<usize>) -> Places {
    let group = groups(&all.map(|p| p.map(|(p, _)| p)));
    let mut found: Places = from_fn(|c| all[c].filter(|(_, seen)| *seen).map(|(p, _)| p));
    for id in 0..=COUNT {
        let members = |seen: bool| (0..=COUNT).filter(move |c| group[*c] == id).filter_map(move |c| all[c].filter(|(_, s)| *s == seen).map(|(p, _)| (c, p)));
        let mut next = found;
        for (card, place) in members(true) {
            // La carte déplacée reste où on l'a posée, sauf si elle suit les autres.
            let free = moved == Some(card);
            let gone = (0..place.row).filter(|row| {
                let empty = members(false).any(|(_, p)| p.row == *row) && !members(true).any(|(_, p)| p.row == *row);
                empty && (!free || members(true).any(|(c, p)| c != card && p.row > *row))
            });
            let between = |gap: Place| members(true).any(|(_, p)| p.row == place.row && gap.col < p.col && p.col < place.col);
            let slide: i32 = members(false).map(|(_, p)| p).filter(|p| p.row == place.row && p.col < place.col && (!free || between(*p))).map(Place::span).sum();
            next[card] = Some(Place { col: (place.col - slide).max(0), row: place.row - gone.count() as i32, ..place });
        }
        // Deux groupes imbriqués pourraient se rencontrer : dans ce cas, celui-ci ne bouge pas.
        if sound(&next, (i32::MAX, i32::MAX)) {
            found = next;
        }
    }
    found
}

impl Layout {
    /// Les cartes montrées, sans le trou de celles qui sont cachées, et ramenées dans l'écran.
    pub fn arrange(&self, shown: Shown, grid: Grid) -> Places {
        fit(close(&from_fn(|c| (c < COUNT).then(|| (self.places[c], shown[c]))), None), grid)
    }

    /// Retient les places montrées ; les cartes éteintes attendent derrière les autres.
    fn keep(&self, places: Places, grid: Grid) -> Self {
        let places = fit(places, grid);
        let end = places.iter().flatten().map(|p| p.row + 1).max().unwrap_or(0);
        Self { places: from_fn(|c| places[c].unwrap_or(Place { col: 0, row: end, ..self.places[c] })), ..*self }
    }

    /// Déplace une carte. Si la case est prise, on échange quand c'est possible, sinon on repousse.
    pub fn shift(&self, shown: Shown, grid: Grid, card: usize, (col, row): (i32, i32)) -> Self {
        let now = self.arrange(shown, grid);
        let Some(from) = now[card] else { return self.clone() };
        let to = Place { col: col.min(grid.0 - from.span()).max(0), row: row.min(grid.1 - 1).max(0), ..from };
        let mut swap = now;
        for place in swap.iter_mut().flatten().filter(|p| p.covers(to)) {
            (place.col, place.row) = (place.col + from.col - to.col, place.row + from.row - to.row);
        }
        swap[card] = Some(to);
        let next = if sound(&swap, grid) { swap } else { push(&now, card, to) };
        // Personne n'a pris l'ancienne place : les autres se resserrent, comme si la carte s'était cachée.
        let hole = free(&next, from).then_some((from, false));
        self.keep(close(&from_fn(|c| if c == COUNT { hole } else { next[c].map(|p| (p, true)) }), Some(card)), grid)
    }

    /// Donne une ou deux colonnes à une carte. Élargie, elle s'aligne sur un bloc de deux.
    pub fn resize(&self, shown: Shown, grid: Grid, card: usize, wide: bool) -> Self {
        let now = self.arrange(shown, grid);
        let Some(from) = now[card] else {
            // Éteinte, elle ne gêne personne : la place se trouvera quand on la rallumera.
            let mut new = self.clone();
            new.places[card].wide = wide;
            return new;
        };
        let col = if wide { (from.col - from.col % 2).min(grid.0 - 2).max(0) } else { from.col };
        self.keep(push(&now, card, Place { col, wide, ..from }), grid)
    }

    /// Emmène les cartes dans un autre coin. Chaque groupe garde sa distance au coin, et qui y est à gauche ou au-dessus de qui.
    pub fn corner(&self, shown: Shown, grid: Grid, left: bool, bottom: bool) -> Self {
        let old = self.arrange(shown, grid);
        let group = groups(&from_fn(|c| old.get(c).copied().flatten()));
        let mut places = old;
        for card in 0..COUNT {
            let Some(p) = &mut places[card] else { continue };
            let mates: Vec<Place> = (0..COUNT).filter(|c| group[*c] == group[card]).filter_map(|c| old[c]).collect();
            if left != self.left {
                // Rangée par rangée : une carte seule contre le bord le reste de l'autre côté.
                let line = || mates.iter().filter(|m| m.row == p.row);
                let ends = line().map(|m| m.col).min().unwrap_or(0) + line().map(|m| m.col + m.span()).max().unwrap_or(0);
                p.col = ends - p.col - p.span();
            }
            if bottom != self.bottom {
                p.row = mates.iter().map(|m| m.row).min().unwrap_or(0) + mates.iter().map(|m| m.row).max().unwrap_or(0) - p.row;
            }
        }
        let first = |at: fn(&Place) -> i32| places.iter().flatten().map(at).min().unwrap_or(0);
        let (col, row) = (first(|p| p.col), first(|p| p.row));
        places.iter_mut().flatten().for_each(|p| (p.col, p.row) = (p.col - col, p.row - row));
        Self { left, bottom, ..self.keep(places, grid) }
    }

    /// Coin haut gauche d'une case, sur un écran de `w` x `h` où tout est à l'échelle `k`.
    pub fn origin(&self, p: Place, (w, h): (f32, f32), k: f32) -> (f32, f32) {
        let real = |cells: i32, margin: i32| ((cells * STEP + margin) as f32 * k).round();
        (
            if self.left { real(p.col, MARGIN) } else { w - real(p.col + p.span(), 0) },
            if self.bottom { h - real(p.row + 1, 0) } else { real(p.row, MARGIN) },
        )
    }

    /// Case la plus proche d'une carte dont le coin haut gauche est en (`x`, `y`) sur ce même écran.
    pub fn nearest(&self, span: i32, (x, y): (f32, f32), (w, h): (f32, f32), k: f32) -> (i32, i32) {
        let cells = |v: f32| (v / (STEP as f32 * k)).round() as i32;
        let margin = MARGIN as f32 * k;
        (if self.left { cells(x - margin) } else { cells(w - x) - span }, if self.bottom { cells(h - y) - 1 } else { cells(y - margin) })
    }

    /// Le coin puis les places, pour le fichier des paramètres ; vides si rien n'a été changé.
    pub fn write(&self) -> [String; 2] {
        if *self == Self::default() {
            return [String::new(), String::new()];
        }
        let places: Vec<String> = NAMES.iter().zip(self.places).map(|(name, p)| format!("{name} {} {} {}", p.col, p.row, p.span())).collect();
        [format!("{} {}", if self.bottom { "bas" } else { "haut" }, if self.left { "gauche" } else { "droite" }), places.join(" | ")]
    }

    pub fn read_corner(&mut self, text: &str) {
        (self.left, self.bottom) = (text.contains("gauche"), text.contains("bas"));
    }

    /// Une carte que le fichier ne connaît pas attend sous les autres. Une place illisible garde sa valeur d'origine ;
    /// `arrange` écarte celles qui se recouvrent.
    pub fn read_places(&mut self, text: &str) {
        let mut known = [false; COUNT];
        for part in text.split('|') {
            let words: Vec<&str> = part.split_whitespace().collect();
            if let [name, col, row, span] = words[..]
                && let Some(card) = card(name)
                && let (Ok(col @ 0..100), Ok(row @ 0..100), Ok(span @ 1..=2)) = (col.parse(), row.parse(), span.parse::<i32>())
            {
                self.places[card] = Place { col, row, wide: span == 2 };
                known[card] = true;
            }
        }
        if let Some(end) = (0..COUNT).filter(|c| known[*c]).map(|c| self.places[c].row + 1).max() {
            (0..COUNT).filter(|c| !known[*c]).for_each(|c| (self.places[c].col, self.places[c].row) = (0, end));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AGENDA, AI, BATTERIES, CLOCK, EXTRA, GITHUB, MUSIC, NOTIFICATIONS, PC, POMODORO, TODO, WEATHER, YEAR};

    const BIG: Grid = (11, 6);
    const EVERY: Shown = [true; COUNT];
    /// Les modules allumés d'origine.
    const ALL: Shown = { let mut shown = [false; COUNT]; let mut c = 0; while c < EXTRA { shown[c] = true; c += 1; } shown };

    fn without(hidden: &[usize]) -> Shown {
        from_fn(|c| c < EXTRA && !hidden.contains(&c))
    }

    fn at(places: Places) -> [Option<(i32, i32)>; EXTRA] {
        from_fn(|c| places[c].map(|p| (p.col, p.row)))
    }

    #[test]
    fn resserrer() {
        let l = Layout::default();
        assert_eq!(at(l.arrange(ALL, BIG)), [Some((0, 0)), Some((1, 1)), Some((0, 1)), Some((0, 2)), Some((0, 3)), Some((1, 4)), Some((0, 4))]);
        // Sans musique ni notifications, les autres remontent.
        assert_eq!(at(l.arrange(without(&[MUSIC, NOTIFICATIONS]), BIG)), [None, Some((1, 0)), Some((0, 0)), Some((0, 1)), None, Some((1, 2)), Some((0, 2))]);
        // Une petite carte dont la voisine est cachée se cale contre le bord.
        assert_eq!(l.arrange(without(&[WEATHER, AI]), BIG)[GITHUB], Some(Place { col: 0, row: 4, wide: false }));
        assert_eq!(l.arrange([false; COUNT], BIG), [None; COUNT]);
        // Allumés, les autres modules se mettent à la suite, puis dans deux colonnes de plus.
        let more = l.arrange(EVERY, BIG);
        assert_eq!(at(more), at(l.arrange(ALL, BIG)));
        assert_eq!([PC, POMODORO, TODO, YEAR, BATTERIES].map(|c| more[c].map(|p| (p.col, p.row))), [Some((0, 5)), Some((1, 5)), Some((2, 0)), Some((2, 1)), Some((2, 2))]);
        let mut one = ALL;
        one[TODO] = true;
        assert_eq!(l.arrange(one, BIG)[TODO], Some(Place { col: 0, row: 5, wide: true }));
        // Un autre groupe ne bouge pas, et la pile s'est refermée quand l'heure et la météo l'ont quittée.
        let far = l.shift(ALL, BIG, CLOCK, (8, 3)).shift(ALL, BIG, WEATHER, (8, 5));
        assert_eq!((far.places[MUSIC].row, far.places[AGENDA].row, far.places[AI].row), (0, 1, 3));
        let seen = at(far.arrange(without(&[MUSIC]), BIG));
        assert_eq!((seen[CLOCK], seen[WEATHER], seen[AGENDA]), (Some((8, 3)), Some((8, 5)), Some((0, 0))));
    }

    #[test]
    fn petit_ecran() {
        // Quatre rangées : la cinquième passe dans deux colonnes de plus, dans le même ordre.
        let seen = at(Layout::default().arrange(ALL, (8, 4)));
        assert_eq!((seen[GITHUB], seen[AI]), (Some((3, 0)), Some((2, 0))));
        // Trop petit pour tout : ce qui ne tient pas n'est pas montré, et rien ne se recouvre.
        let tiny = Layout::default().arrange(ALL, (2, 3));
        assert!(sound(&tiny, (2, 3)) && tiny.iter().flatten().count() == 4);
    }

    #[test]
    fn deplacer() {
        let l = Layout::default();
        let swap = l.shift(ALL, BIG, CLOCK, (0, 1));
        assert_eq!((swap.places[CLOCK].col, swap.places[WEATHER].col), (0, 1));
        // Une grande sur deux petites : elles échangent leurs rangées.
        let up = at(l.shift(ALL, BIG, AGENDA, (0, 1)).arrange(ALL, BIG));
        assert_eq!((up[AGENDA], up[CLOCK], up[WEATHER]), (Some((0, 1)), Some((1, 2)), Some((0, 2))));
        // Une petite sur une grande : l'échange est impossible, la grande est repoussée et rien ne se perd.
        let down = l.shift(ALL, BIG, CLOCK, (1, 0));
        assert!(sound(&down.arrange(ALL, BIG), BIG) && down.arrange(ALL, BIG).iter().flatten().count() == EXTRA);
        assert_eq!(down.places[CLOCK], Place { col: 1, row: 0, wide: false });
        // Tout au bout, elle suit les autres qui remontent ; au loin, elle reste où on l'a lâchée, sans sortir de l'écran.
        let last = l.shift(ALL, BIG, MUSIC, (-4, 40)).places;
        assert_eq!((last[CLOCK].row, last[AI].row, last[MUSIC].row), (0, 3, 4));
        let away = l.shift(ALL, BIG, MUSIC, (40, 40)).places;
        assert_eq!((away[MUSIC], away[CLOCK].row), (Place { col: 9, row: 5, wide: true }, 0));
        // Un trou voulu reste un trou : la dernière carte peut s'écarter, et une petite seule choisir son côté.
        let alone = l.shift(ALL, BIG, GITHUB, (8, 0)).shift(ALL, BIG, AI, (1, 4));
        assert_eq!((alone.places[AI].col, alone.places[AI].row), (1, 4));
        assert_eq!(alone.shift(ALL, BIG, AI, (0, 5)).places[AI].row, 5);
        // La météo passe de l'autre côté de l'heure, qui prend sa place au bord.
        let side = l.shift(ALL, BIG, WEATHER, (2, 1)).places;
        assert_eq!((side[CLOCK].col, side[WEATHER].col), (0, 1));
        // N'importe quelle suite de gestes garde toutes les cartes à l'écran, sans recouvrement.
        let (mut l, mut n) = (l, 7u32);
        for _ in 0..3000 {
            n = n.wrapping_mul(1103515245).wrapping_add(12345);
            let (card, a, b) = ((n >> 16) as usize % COUNT, (n >> 20) as i32 % 12, (n >> 24) as i32 % 7);
            let gone = (n >> 9) as usize % (COUNT + 2);
            let shown = from_fn(|c| c != gone);
            l = match n >> 28 {
                0..=9 => l.shift(shown, BIG, card, (a, b)),
                10..=12 => l.resize(shown, BIG, card, a > 5),
                _ => l.corner(shown, BIG, a > 5, b > 3),
            };
            let seen = l.arrange(shown, BIG);
            assert!(sound(&seen, BIG) && seen.map(|p| p.is_some()) == shown);
            assert!(sound(&l.arrange(EVERY, BIG), BIG) && l.arrange(EVERY, BIG).iter().all(Option::is_some));
        }
    }

    #[test]
    fn largeur() {
        let l = Layout::default().resize(ALL, BIG, CLOCK, true);
        assert_eq!(l.places[CLOCK], Place { col: 0, row: 1, wide: true });
        assert_eq!((l.places[WEATHER].row, l.places[AGENDA].row, l.places[AI].row), (2, 3, 5));
        assert_eq!(Layout::default().resize(ALL, BIG, AGENDA, false).places[AGENDA], Place { col: 0, row: 2, wide: false });
    }

    #[test]
    fn coins() {
        let l = Layout::default();
        let there = l.corner(ALL, BIG, true, true);
        // La musique reste en haut du groupe et l'heure à gauche de la météo.
        assert_eq!((there.places[MUSIC].row, there.places[AI].row, there.places[CLOCK].col, there.places[WEATHER].col), (4, 0, 0, 1));
        assert_eq!(there.corner(ALL, BIG, false, false).arrange(ALL, BIG), l.arrange(ALL, BIG));
        // Une carte à l'écart ne prend pas le coin à la place des autres.
        let apart = l.shift(ALL, BIG, GITHUB, (6, 2)).corner(ALL, BIG, true, true);
        assert_eq!((apart.places[AI].col, apart.places[AI].row, apart.places[GITHUB].col, apart.places[GITHUB].row), (0, 0, 6, 2));
        let (screen, card) = ((1920.0, 1040.0), l.places[CLOCK]);
        assert_eq!(l.origin(card, screen, 1.0), (1596.0, 176.0));
        assert_eq!(there.origin(there.places[AI], screen, 1.0), (176.0, 878.0));
        for l in [l, there] {
            for p in l.places {
                assert_eq!(l.nearest(p.span(), l.origin(p, screen, 0.33), screen, 0.33), (p.col, p.row));
            }
        }
    }

    #[test]
    fn fichier() {
        let mut l = Layout::default();
        l.read_places("Musique 3 a 2 | Inconnue 0 0 1 | Heure 200 0 1 | Météo 1 1 7 | n’importe quoi");
        assert_eq!(l, Layout::default());
        l.read_places("Musique 0 1 1 | Heure 0 1 1");
        assert!(sound(&l.arrange(EVERY, BIG), BIG));
        // Les modules ajoutés depuis ne déplacent pas une carte rangée à l'écart.
        let mut old = Layout::default();
        old.read_places("Musique 0 0 2 | Heure 1 1 1 | Météo 0 1 1 | Agenda 0 2 2 | Notifications 0 3 2 | GitHub 1 4 1 | IA 0 8 1");
        assert_eq!(old.arrange(ALL, (11, 12))[AI], Some(Place { col: 0, row: 8, wide: false }));
        assert_eq!(old.places[TODO], Place { col: 0, row: 9, wide: true });
    }
}
