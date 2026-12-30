//! Pomodoro : des séances de travail coupées par des pauses. Il compte en minutes, et ne se réveille que lorsqu'un point de l'anneau s'éteint.

use std::f32::consts::{FRAC_PI_2, TAU};

use crate::cards::{card, clock_text};
use crate::data_dir;
use crate::draw::{Canvas, DIM, HOT, OFF, ON, Weight::*, measure};
use crate::lang::{t, tf};

const MINUTE: i64 = 60_000;
/// Points de l'anneau.
const DOTS: i64 = 60;
/// Après trois heures sans rien, on repart à la première séance.
const FORGET: i64 = 180 * MINUTE;

/// Durées en minutes, et nombre de séances avant la grande pause.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Plan {
    pub work: i64,
    pub short: i64,
    pub long: i64,
    pub rounds: i64,
}

impl Default for Plan {
    fn default() -> Self {
        Self { work: 25, short: 5, long: 15, rounds: 4 }
    }
}

impl Plan {
    /// Le réglage numéro `i`, dans l'ordre de la page : sa valeur, son pas, et ses bornes.
    pub fn knob(&mut self, i: usize) -> (&mut i64, i64, std::ops::RangeInclusive<i64>) {
        match i {
            0 => (&mut self.work, 5, 5..=90),
            1 => (&mut self.short, 1, 1..=30),
            2 => (&mut self.long, 5, 5..=60),
            _ => (&mut self.rounds, 1, 2..=6),
        }
    }

    /// Un cran de plus ou de moins, sans sortir des bornes.
    pub fn turn(&mut self, i: usize, more: bool) {
        let (value, step, range) = self.knob(i);
        *value = (*value + if more { step } else { -step }).clamp(*range.start(), *range.end());
    }

    pub fn write(&self) -> String {
        if *self == Self::default() { String::new() } else { format!("{} {} {} {}", self.work, self.short, self.long, self.rounds) }
    }

    /// Une valeur illisible ou hors des bornes garde celle d'origine.
    pub fn read(text: &str) -> Self {
        let mut plan = Self::default();
        for (i, word) in text.split_whitespace().take(4).enumerate() {
            let (value, _, range) = plan.knob(i);
            *value = word.parse().ok().filter(|v| range.contains(v)).unwrap_or(*value);
        }
        plan
    }

    fn length(&self, phase: Phase) -> i64 {
        MINUTE * match phase {
            Phase::Work => self.work,
            Phase::Short => self.short,
            Phase::Long => self.long,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Phase {
    #[default]
    Work,
    Short,
    Long,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Self::Work => t("Concentration", "Focus"),
            Self::Short => t("Pause", "Break"),
            Self::Long => t("Grande pause", "Long break"),
        }
    }
}

/// Où en est le minuteur ; les instants sont en ms depuis 1970.
#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    /// Pas commencée.
    Ready,
    Running { end: i64 },
    Paused { left: i64 },
}

#[derive(Clone, PartialEq, Debug)]
pub struct Pomodoro {
    phase: Phase,
    state: State,
    /// Séances finies depuis la dernière grande pause.
    done: i64,
    /// Dernier changement.
    at: i64,
}

impl Default for Pomodoro {
    fn default() -> Self {
        Self { phase: Phase::Work, state: State::Ready, done: 0, at: 0 }
    }
}

impl Pomodoro {
    /// Celui du dernier lancement : une mise à jour ou un redémarrage ne fait pas perdre une séance.
    pub fn load() -> Self {
        std::fs::read_to_string(data_dir().join("pomodoro.txt")).ok().and_then(|text| Self::parse(&text)).unwrap_or_default()
    }

    pub fn save(&self) {
        _ = std::fs::write(data_dir().join("pomodoro.txt"), self.write());
    }

    fn write(&self) -> String {
        let (word, value) = match self.state {
            State::Ready => ("prêt", 0),
            State::Running { end } => ("fin", end),
            State::Paused { left } => ("reste", left),
        };
        format!("{} {word} {value} {} {}\n", self.phase as u8, self.done, self.at)
    }

    fn parse(text: &str) -> Option<Self> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let [phase, word, value, done, at] = words[..] else { return None };
        let value: i64 = value.parse().ok().filter(|v| *v >= 0)?;
        Some(Self {
            phase: [Phase::Work, Phase::Short, Phase::Long].into_iter().nth(phase.parse().ok()?)?,
            state: match word {
                "fin" => State::Running { end: value },
                "reste" => State::Paused { left: value },
                _ => State::Ready,
            },
            done: done.parse().ok().filter(|d| (0..10).contains(d))?,
            at: at.parse().ok()?,
        })
    }

    /// Une séance ou une pause est en route, même arrêtée.
    pub fn started(&self) -> bool {
        self.state != State::Ready
    }

    pub fn running(&self) -> bool {
        matches!(self.state, State::Running { .. })
    }

    fn left(&self, plan: &Plan, now: i64) -> i64 {
        let length = plan.length(self.phase);
        match self.state {
            State::Ready => length,
            // Une horloge reculée, ou une durée raccourcie en route, ne dépasse pas un tour d'anneau.
            State::Running { end } => (end - now).clamp(0, length),
            State::Paused { left } => left.min(length),
        }
    }

    /// Clic : commence, met en pause ou reprend.
    pub fn toggle(&mut self, plan: &Plan, now: i64) {
        if self.phase == Phase::Work && self.state == State::Ready && now - self.at > FORGET {
            self.done = 0;
        }
        let left = self.left(plan, now);
        self.state = if self.running() { State::Paused { left } } else { State::Running { end: now + left } };
        self.at = now;
    }

    /// Ce que fait « passer », en un mot pour le menu.
    pub fn next_name(&self) -> &'static str {
        if self.phase == Phase::Work { t("Passer à la pause", "Skip to the break") } else { t("Finir la pause", "End the break") }
    }

    /// La pause est finie, et la séance suivante attend un clic.
    pub fn waiting(&self) -> bool {
        self.phase == Phase::Work && !self.started()
    }

    /// Passe à la suite sans attendre la fin.
    pub fn skip(&mut self, plan: &Plan, now: i64) {
        let going = self.running();
        self.next(plan, now);
        // Passer une pause lance la séance si le minuteur tournait.
        if going && self.phase == Phase::Work {
            self.state = State::Running { end: now + plan.length(Phase::Work) };
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// La suite, à partir de `at` : une pause commence d'elle-même, une séance attend qu'on soit revenu.
    fn next(&mut self, plan: &Plan, at: i64) {
        self.at = at;
        if self.phase == Phase::Work {
            self.done += 1;
            self.phase = if self.done >= plan.rounds { Phase::Long } else { Phase::Short };
            self.state = State::Running { end: at + plan.length(self.phase) };
        } else {
            if self.phase == Phase::Long {
                self.done = 0;
            }
            (self.phase, self.state) = (Phase::Work, State::Ready);
        }
    }

    /// Avance jusqu'à maintenant. Vrai si une séance ou une pause vient de finir.
    pub fn advance(&mut self, plan: &Plan, now: i64) -> bool {
        let mut ended = false;
        while let State::Running { end } = self.state && end <= now {
            self.next(plan, end);
            ended = true;
        }
        ended
    }

    /// Ce qu'on annonce à la fin d'une séance ou d'une pause.
    pub fn news(&self, plan: &Plan) -> (&'static str, String) {
        match self.phase {
            Phase::Work => (t("La pause est finie", "The break is over"), t("Clique ici pour lancer la prochaine séance.", "Click here to start the next session.").into()),
            phase => (t("Séance terminée", "Session done"), tf!("{} min de pause, tu l’as bien méritée.", "{} min break, you earned it.", plan.length(phase) / MINUTE)),
        }
    }

    /// Attente (ms) avant que l'image change : un point qui s'éteint, une minute de moins, ou la fin.
    pub fn wait(&self, plan: &Plan, now: i64) -> Option<u32> {
        let State::Running { end } = self.state else { return None };
        let (left, dot) = ((end - now).max(0), plan.length(self.phase) / DOTS);
        let until = |step: i64| (left - 1).rem_euclid(step) + 1;
        Some(until(dot).min(until(MINUTE)) as u32)
    }

    fn sessions(&self, c: &mut Canvas, x: f32, y: f32, step: f32, plan: &Plan) {
        for i in 0..plan.rounds {
            let now = self.phase == Phase::Work && i == self.done;
            let (r, color) = if now { (2.8, HOT) } else if i < self.done { (2.5, ON) } else { (2.0, 0x4a4a51) };
            c.disc(x + i as f32 * step, y, r, color);
        }
    }

    /// `at` : la minute locale, pour l'heure de fin.
    pub fn draw(&self, plan: &Plan, now: i64, at: i64, wide: bool) -> Canvas {
        let mut c = card(wide);
        let (left, length) = (self.left(plan, now), plan.length(self.phase));
        let lit = (left * DOTS + length - 1) / length;
        let fresh = self.state == State::Ready;
        for i in 0..DOTS {
            // Le temps restant s'éteint dans le sens des aiguilles.
            let a = i as f32 / DOTS as f32 * TAU - FRAC_PI_2;
            let (r, color) = match i - (DOTS - lit) {
                0 if !fresh => (2.6, HOT),
                0.. if self.phase == Phase::Work => (2.0, ON),
                0.. => (2.0, 0x9a9aa2),
                _ => (1.5, OFF),
            };
            c.disc(74.0 + 61.0 * a.cos(), 74.0 + 61.0 * a.sin(), r, color);
        }
        let minutes = ((left + MINUTE - 1) / MINUTE).to_string();
        let width = minutes.len() as i32 * 30 - 6;
        c.digits(&minutes, 74 - width / 2, if wide { 57 } else { 51 }, 5, 4, if fresh || self.running() { ON } else { DIM });
        let (word, play) = match self.state {
            State::Ready => (t("Démarrer", "Start"), true),
            State::Paused { .. } => (t("Reprendre", "Resume"), true),
            State::Running { .. } => (self.phase.name(), false),
        };
        if !wide {
            self.sessions(&mut c, 74.0 - (plan.rounds - 1) as f32 * 4.5, 39.0, 9.0, plan);
            // Le petit triangle dit qu'un clic lance le minuteur.
            let room = if play { 11.0 } else { 0.0 };
            let start = 74.0 - (measure(word, 11.0, Regular) + room) / 2.0;
            if play {
                c.triangle(start, 101.0, 7.0, 4.2, HOT);
            }
            c.text(word, start + room, 105.0, 11.0, Regular, if play { ON } else { DIM }, 0.0, 92.0);
            return c;
        }
        c.text("min", 74.0, 107.0, 11.0, Regular, DIM, 0.5, 40.0);

        let round = (self.done + i64::from(self.phase == Phase::Work)).min(plan.rounds);
        c.text(self.phase.name(), 166.0, 31.0, 15.0, Semibold, ON, 0.0, 128.0);
        let detail = match self.state {
            State::Running { .. } => tf!("jusqu’à {}", "until {}", clock_text(at + (left + MINUTE / 2) / MINUTE)),
            State::Paused { .. } => t("en pause", "paused").into(),
            State::Ready => t("prêt à commencer", "ready to start").into(),
        };
        c.text(&detail, 166.0, 48.0, 12.0, Regular, DIM, 0.0, 128.0);
        self.sessions(&mut c, 169.0, 67.0, 11.0, plan);
        let count = 169.0 + plan.rounds as f32 * 11.0;
        c.text(&format!("{round} / {}", plan.rounds), count, 71.0, 11.0, Regular, DIM, 0.0, 60.0);

        let (x, y) = MAIN;
        c.disc(x, y, 18.0, 0x2b2b30);
        if self.running() {
            c.rect(x - 6.0, y - 6.5, 4.0, 13.0, ON);
            c.rect(x + 2.0, y - 6.5, 4.0, 13.0, ON);
        } else {
            c.triangle(x - 5.0, y, 12.0, 6.8, HOT);
        }
        let (x, y) = NEXT;
        c.triangle(x - 6.0, y, 9.0, 5.2, ON);
        c.rect(x + 4.0, y - 5.2, 2.0, 10.4, ON);
        c.text(if self.phase == Phase::Work { t("passer", "skip") } else { t("au travail", "focus") }, x + 14.0, y + 4.0, 11.0, Regular, DIM, 0.0, 60.0);
        c
    }
}

/// Exemple de la présentation : une séance bien entamée.
pub fn example(at: i64, wide: bool) -> Canvas {
    let left = 18 * MINUTE + 24_000;
    Pomodoro { phase: Phase::Work, state: State::Running { end: left }, done: 2, at: 0 }.draw(&Plan::default(), 0, at, wide)
}

/// Milieu des deux boutons d'une carte large.
const MAIN: (f32, f32) = (184.0, 109.0);
const NEXT: (f32, f32) = (224.0, 109.0);

/// Vrai sur le bouton qui passe à la suite ; ailleurs, un clic lance ou arrête le minuteur.
pub fn on_skip(x: i32, y: i32, wide: bool) -> bool {
    wide && (210..300).contains(&x) && (90..130).contains(&y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::tests::{nothing_cut, save};
    use crate::lang::Lang;

    #[test]
    fn un_cycle() {
        let plan = Plan { rounds: 2, ..Default::default() };
        let mut p = Pomodoro::default();
        let mut now = 1_000 * MINUTE;
        assert_eq!((p.wait(&plan, now), p.advance(&plan, now)), (None, false));
        p.toggle(&plan, now);
        // Un point de 25 s, puis le changement de minute.
        assert_eq!(p.wait(&plan, now), Some(25_000));
        assert_eq!(p.wait(&plan, now + 50_000), Some(10_000));
        // En pause, le temps ne passe pas.
        p.toggle(&plan, now + MINUTE);
        assert_eq!((p.left(&plan, now + 9 * MINUTE), p.wait(&plan, now)), (24 * MINUTE, None));
        now += 9 * MINUTE;
        p.toggle(&plan, now);
        now += 24 * MINUTE;
        assert!(!p.advance(&plan, now - 1) && p.advance(&plan, now));
        assert_eq!((p.phase, p.running(), p.done), (Phase::Short, true, 1));
        // La pause finie, la séance suivante attend.
        now += 5 * MINUTE;
        assert!(p.advance(&plan, now));
        assert_eq!((p.phase, p.state), (Phase::Work, State::Ready));
        // Le PC a dormi : la séance et la grande pause sont passées, et le compte repart.
        p.toggle(&plan, now);
        assert!(p.advance(&plan, now + 600 * MINUTE));
        assert_eq!((p.phase, p.state, p.done), (Phase::Work, State::Ready, 0));
        // Passer la séance ouvre la pause, passer la pause relance une séance.
        p.toggle(&plan, now);
        p.skip(&plan, now);
        assert_eq!((p.phase, p.running()), (Phase::Short, true));
        p.skip(&plan, now);
        assert_eq!((p.phase, p.running(), p.done), (Phase::Work, true, 1));
        // Le lendemain, on repart à la première.
        p.state = State::Ready;
        p.toggle(&plan, now + FORGET + 1);
        assert_eq!(p.done, 0);
    }

    /// Une séance entière ne redessine la carte qu'une centaine de fois.
    #[test]
    fn peu_de_reveils() {
        let (plan, mut p, mut now, mut count) = (Plan::default(), Pomodoro::default(), 0, 0);
        p.toggle(&plan, now);
        while !p.advance(&plan, now) {
            now += i64::from(p.wait(&plan, now).unwrap());
            count += 1;
        }
        assert_eq!((now, count), (25 * MINUTE, 80));
    }

    #[test]
    fn fichier() {
        let mut p = Pomodoro::default();
        assert_eq!(Pomodoro::parse(&p.write()), Some(p.clone()));
        p.toggle(&Plan::default(), 5_000);
        assert_eq!(Pomodoro::parse(&p.write()), Some(p.clone()));
        p.toggle(&Plan::default(), 9_000);
        assert_eq!(Pomodoro::parse(&p.write()), Some(p));
        assert_eq!(["", "0 fin", "7 fin 1 0 0", "0 fin -4 0 0", "0 fin 1 99 0"].map(Pomodoro::parse), [const { None }; 5]);
        let plan = Plan { work: 50, short: 10, long: 30, rounds: 3 };
        assert_eq!((Plan::read(&plan.write()), Plan::read(""), Plan::read("7000 x 20")), (plan, Plan::default(), Plan { long: 20, ..Default::default() }));
        let mut plan = Plan::default();
        (0..40).for_each(|_| plan.turn(0, true));
        (0..40).for_each(|_| plan.turn(3, false));
        assert_eq!((plan.work, plan.rounds), (90, 2));
    }

    #[test]
    fn apercus() {
        for lang in Lang::ALL {
            lang.set();
            let (plan, now) = (Plan::default(), 10_000 * MINUTE);
            let started = |phase, done, left: i64, state: fn(i64) -> State| Pomodoro { phase, state: state(left), done, at: now };
            let run = |left| State::Running { end: 10_000 * MINUTE + left };
            let list = [
                ("pret", Pomodoro::default()),
                ("cours", started(Phase::Work, 2, 18 * MINUTE + 24_000, run)),
                ("fin", started(Phase::Work, 3, 20_000, run)),
                ("arret", started(Phase::Work, 1, 7 * MINUTE, |left| State::Paused { left })),
                ("pause", started(Phase::Short, 1, 4 * MINUTE, run)),
                ("grande", started(Phase::Long, 4, 11 * MINUTE, run)),
            ];
            for (name, p) in &list {
                for wide in [false, true] {
                    save(&format!("pomodoro-{name}-{}", 1 + i32::from(wide)), &p.draw(&plan, now, 872, wide));
                }
            }
            let big = Plan { rounds: 6, ..plan };
            save("pomodoro-six-2", &list[2].1.draw(&big, now, 1439, true));
            save("pomodoro-six-1", &list[2].1.draw(&big, now, 1439, false));
        }
        nothing_cut(&[]);
    }
}
