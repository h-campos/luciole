//! Tâches : une liste gardée dans un petit fichier de ce PC, lue une seule fois. Une tâche cochée s'en va le lendemain.

use std::path::PathBuf;

use crate::agenda;
use crate::cards::{card, header, message};
use crate::data_dir;
use crate::draw::{Canvas, DIM, HOT, ON, Weight::*, measure};
use crate::lang::{t, tf};

/// De quoi remplir la carte dix fois.
const MOST: usize = 40;
/// Lignes d'une carte, leur hauteur, et le haut de la première.
const ROWS: usize = 4;
const PITCH: i32 = 26;
const TOP: i32 = 37;

#[derive(Clone, PartialEq, Debug)]
pub struct Task {
    pub text: String,
    /// Le jour où elle a été cochée.
    pub done: Option<i64>,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Tasks(pub Vec<Task>);

impl Tasks {
    fn file() -> PathBuf {
        data_dir().join("taches.txt")
    }

    pub fn load(today: i64) -> Self {
        let mut tasks = std::fs::read_to_string(Self::file()).map_or_else(|_| Self::default(), |text| Self::parse(&text));
        tasks.settle(today);
        tasks
    }

    pub fn save(&self) -> bool {
        std::fs::create_dir_all(data_dir()).and_then(|()| std::fs::write(Self::file(), self.write())).is_ok()
    }

    /// Une tâche par ligne, « à faire » ou « faite » avec le jour où elle a été cochée.
    fn write(&self) -> String {
        let line = |task: &Task| match task.done {
            None => format!("[ ] {}\n", task.text),
            Some(day) => {
                let (y, m, d) = agenda::date(day);
                format!("[x {y}-{m:02}-{d:02}] {}\n", task.text)
            }
        };
        self.0.iter().map(line).collect()
    }

    /// Une ligne sans case est une tâche à faire : le fichier peut s'écrire à la main.
    fn parse(text: &str) -> Self {
        let read = |line: &str| {
            let (done, text) = match line.strip_prefix('[').and_then(|l| l.split_once(']')) {
                Some((mark, text)) => (mark.trim().strip_prefix('x').map(|day| {
                    let numbers: Vec<i64> = day.trim().split('-').filter_map(|n| n.parse().ok()).collect();
                    if let [y, m @ 1..=12, d @ 1..=31] = numbers[..] { agenda::days(y, m, d) } else { 0 }
                }), text),
                None => (None, line),
            };
            Some(Task { text: tidy(text)?, done })
        };
        Self(text.trim_start_matches('\u{feff}').lines().filter_map(read).take(MOST).collect())
    }

    /// Faux si le texte est vide ou la liste pleine.
    pub fn add(&mut self, text: &str) -> bool {
        let Some(text) = tidy(text).filter(|_| self.0.len() < MOST) else { return false };
        // Après ce qui reste à faire, avant ce qui est fait.
        let at = self.0.iter().rposition(|t| t.done.is_none()).map_or(0, |i| i + 1);
        self.0.insert(at, Task { text, done: None });
        true
    }

    pub fn full(&self) -> bool {
        self.0.len() >= MOST
    }

    pub fn toggle(&mut self, i: usize, today: i64) {
        if let Some(task) = self.0.get_mut(i) {
            task.done = if task.done.is_some() { None } else { Some(today) };
        }
    }

    pub fn left(&self) -> usize {
        self.0.iter().filter(|t| t.done.is_none()).count()
    }

    /// Ce qui est fait passe à la fin, et disparaît le lendemain. Vrai si quelque chose a bougé.
    pub fn settle(&mut self, today: i64) -> bool {
        let old = |t: &Task| t.done.is_some_and(|day| day != today);
        let moved = self.0.iter().any(old) || !self.0.is_sorted_by_key(|t| t.done.is_some());
        if moved {
            self.0.retain(|t| !old(t));
            self.0.sort_by_key(|t| t.done.is_some());
        }
        moved
    }

    pub fn draw(&self, wide: bool) -> Canvas {
        let mut c = card(wide);
        let (left, right) = (self.left(), c.w as f32 - 16.0);
        let count = match (left, self.0.len()) {
            (_, 0) => String::new(),
            (0, _) => t("tout est fait", "all done").into(),
            (n, _) if wide => tf!("{n} à faire", "{n} to do"),
            (n, _) => n.to_string(),
        };
        header(&mut c, t("Tâches", "To-do"), "");
        // Un plus pour en ajouter, et le compte à côté.
        c.rect(right - 11.0, 21.5, 11.0, 2.0, ON);
        c.rect(right - 6.5, 17.0, 2.0, 11.0, ON);
        if wide || left > 0 {
            c.text(&count, right - 21.0, 27.0, 12.0, Regular, DIM, 1.0, 120.0);
        }
        if self.0.is_empty() {
            message(&mut c, t("Rien à faire", "Nothing to do"), t("Clique pour ajouter une tâche", "Click to add a task"));
            return c;
        }
        let more = self.0.len().saturating_sub(ROWS);
        for (i, task) in self.0.iter().take(ROWS).enumerate() {
            let y = (TOP + i as i32 * PITCH) as f32 + PITCH as f32 / 2.0;
            check(&mut c, 22.0, y, task.done.is_some(), false);
            // La dernière ligne laisse la place de dire combien il en reste plus bas.
            let note = if i + 1 == ROWS && more > 0 { format!("+{more}") } else { String::new() };
            let room = if note.is_empty() { 0.0 } else { measure(&note, 11.0, Regular) + 8.0 };
            let max = right - 36.0 - room;
            c.text(&task.text, 36.0, y + 4.5, 12.5, Regular, if task.done.is_some() { 0x6b6b73 } else { ON }, 0.0, max);
            if task.done.is_some() {
                c.rect(36.0, y + 0.5, measure(&task.text, 12.5, Regular).min(max), 1.0, 0x6b6b73);
            }
            c.text(&note, right, y + 4.5, 11.0, Regular, DIM, 1.0, 40.0);
        }
        c
    }
}

/// Un texte d'une seule ligne, sans espaces autour.
fn tidy(text: &str) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then(|| text.chars().take(80).collect())
}

/// Rond à cocher : un anneau vide, ou plein avec sa coche.
pub fn check(c: &mut Canvas, x: f32, y: f32, done: bool, hot: bool) {
    if done {
        c.disc(x, y, 6.5, if hot { DIM } else { 0x6b6b73 });
        for (dx, dy) in [(-2.8, 0.2), (-1.0, 2.0), (0.8, 0.2), (2.6, -1.6)] {
            c.disc(x + dx, y + dy, 1.0, 0x0a0a0b);
        }
    } else {
        c.outline(x - 5.75, y - 5.75, 11.5, 11.5, 5.75, if hot { HOT } else { DIM });
    }
}

/// Ce qu'on touche sur la carte : une tâche, ou de quoi en ajouter.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Add,
    Task(usize),
}

pub fn hit(tasks: &Tasks, x: i32, y: i32, wide: bool) -> Option<Hit> {
    let width = if wide { 310 } else { 148 };
    if tasks.0.is_empty() || y < TOP && x > width - 48 {
        return Some(Hit::Add);
    }
    let row = usize::try_from((y - TOP).div_euclid(PITCH)).ok()?;
    (row < ROWS.min(tasks.0.len())).then_some(Hit::Task(row))
}

/// Exemple de la présentation.
pub fn example(wide: bool) -> Canvas {
    let list = [(t("Envoyer le devis", "Send the quote"), false), (t("Réserver le train", "Book the train"), false), (t("Rappeler Marc", "Call Marc back"), false), (t("Acheter du pain", "Buy some bread"), true)];
    Tasks(list.map(|(text, done)| Task { text: text.into(), done: done.then_some(0) }).into()).draw(wide)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::tests::{nothing_cut, save};
    use crate::lang::Lang;

    fn list(items: &[(&str, bool)]) -> Tasks {
        Tasks(items.iter().map(|(text, done)| Task { text: (*text).into(), done: done.then_some(7) }).collect())
    }

    #[test]
    fn cocher() {
        let mut tasks = Tasks::default();
        assert!(!tasks.add("   ") && tasks.add(" Acheter \n du  pain ") && tasks.add("Lire"));
        assert_eq!(tasks.0[0].text, "Acheter du pain");
        tasks.toggle(0, 7);
        // Une coche ne déplace rien tout de suite : un clic de trop se rattrape au même endroit.
        assert_eq!((tasks.0[0].done, tasks.left()), (Some(7), 1));
        assert!(tasks.settle(7) && !tasks.settle(7));
        assert_eq!(tasks.0.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["Lire", "Acheter du pain"]);
        assert!(tasks.add("Courir"));
        assert_eq!(tasks.0[1].text, "Courir");
        // Le lendemain, ce qui est fait s'en va.
        assert!(tasks.settle(8));
        assert_eq!((tasks.0.len(), tasks.left()), (2, 2));
        while tasks.add("encore") {}
        assert_eq!((tasks.0.len(), tasks.full()), (MOST, true));
    }

    #[test]
    fn fichier() {
        let day = agenda::days(2026, 12, 30);
        let tasks = Tasks(vec![Task { text: "Lire [tout] ça".into(), done: None }, Task { text: "Payer".into(), done: Some(day) }]);
        assert_eq!(tasks.write(), "[ ] Lire [tout] ça\n[x 2026-12-30] Payer\n");
        assert_eq!(Tasks::parse(&tasks.write()), tasks);
        assert_eq!(Tasks::parse("\u{feff}à la main\r\n\r\n[x] vieille\n[ ]\n"), Tasks(vec![Task { text: "à la main".into(), done: None }, Task { text: "vieille".into(), done: Some(0) }]));
    }

    #[test]
    fn zones() {
        let tasks = list(&[("a", false), ("b", false)]);
        assert_eq!([(290, 20), (20, 20), (60, 40), (60, 64), (60, 100)].map(|(x, y)| hit(&tasks, x, y, true)), [Some(Hit::Add), None, Some(Hit::Task(0)), Some(Hit::Task(1)), None]);
        assert_eq!(hit(&Tasks::default(), 5, 140, false), Some(Hit::Add));
    }

    #[test]
    fn apercus() {
        for lang in Lang::ALL {
            lang.set();
            let long = "Une tâche au nom franchement interminable, écrite d’un trait";
            let all = [
                ("vide", Tasks::default()),
                ("une", list(&[("Rappeler Marc", false)])),
                ("faites", list(&[("Rappeler Marc", true), ("Lire", true)])),
                ("pleine", list(&[("Rappeler Marc", false), ("Lire", true), (long, false), (long, true), ("e", false), ("f", false), ("g", false)])),
            ];
            for wide in [false, true] {
                for (name, tasks) in &all {
                    save(&format!("taches-{name}-{}", 1 + i32::from(wide)), &tasks.draw(wide));
                }
            }
            nothing_cut(&["interminable"]);
        }
    }
}
