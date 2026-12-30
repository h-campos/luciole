//! Année : un point par jour, et le compte à rebours jusqu'à une date choisie. L'image ne change qu'une fois par jour.

use crate::agenda;
use crate::cards::{card, day_name, month_name};
use crate::draw::{Canvas, DIM, HOT, ON, Weight::*};
use crate::lang::{english, t, tf};

/// Une date à attendre, et son nom s'il y en a un.
#[derive(Clone, PartialEq, Debug)]
pub struct Target {
    pub day: i64,
    pub name: String,
}

/// « 14 février », ou « 14 février 2028 » si ce n'est pas l'année en cours.
pub fn date_text(day: i64, year: i64) -> String {
    let (y, m, d) = agenda::date(day);
    let first = if d == 1 && !english() { "er" } else { "" };
    let short = format!("{d}{first} {}", if english() { month_name(m).to_owned() } else { month_name(m).to_lowercase() });
    if y == year { short } else { format!("{short} {y}") }
}

/// Ce que la carte attend : la date choisie si elle n'est pas passée, sinon le 1er janvier.
fn goal(today: i64, year: i64, target: Option<&Target>) -> (i64, String) {
    match target.filter(|t| t.day >= today) {
        Some(goal) if goal.name.is_empty() => (goal.day, date_text(goal.day, year)),
        Some(goal) => (goal.day, goal.name.clone()),
        None => (agenda::days(year + 1, 1, 1), (year + 1).to_string()),
    }
}

pub fn draw(today: i64, target: Option<&Target>, wide: bool) -> Canvas {
    let mut c = card(wide);
    let year = agenda::date(today).0;
    let first = agenda::days(year, 1, 1);
    let count = agenda::days(year + 1, 1, 1) - first;
    let (day, name) = goal(today, year, target);
    let chosen = target.is_some_and(|t| t.day == day);

    // Un point par jour, semaine après semaine.
    let (columns, x, y, step) = if wide { (41, 18.0, 18.0, 6.85) } else { (23, 17.0, 17.0, 5.18) };
    let k = step / 6.85;
    for i in 0..count {
        let (r, color) = match first + i {
            d if d == today => (3.0 * k, HOT),
            d if d < today => (2.1 * k, ON),
            d if chosen && d == day => (2.8 * k, HOT),
            d if chosen && d < day => (2.1 * k, 0x6b6b73),
            _ => (1.3 * k, 0x3a3a40),
        };
        c.disc(x + (i % columns) as f32 * step, y + (i / columns) as f32 * step, r, color);
    }

    let left = day - today;
    if !wide {
        if left == 0 {
            c.text(t("Aujourd’hui", "Today"), 15.0, 119.0, 13.0, Semibold, HOT, 0.0, 118.0);
            c.text(&name, 15.0, 134.0, 11.0, Regular, DIM, 0.0, 118.0);
            return c;
        }
        let digits = left.to_string();
        c.digits(&digits, 15, 112, 3, 2, ON);
        let x = 15.0 + digits.len() as f32 * 18.0 + 4.0;
        // Au-delà de mille jours, les chiffres prennent la place du mot.
        c.text(if left < 1000 { days_before(left) } else { t("jours", "days") }, x, 120.0, 11.0, Regular, DIM, 0.0, 133.0 - x);
        c.text(&name, x, 133.0, 11.0, Semibold, ON, 0.0, 133.0 - x);
        return c;
    }
    let done = tf!("{} %", "{}%", (today - first + 1) * 100 / count);
    c.text(&done, 294.0, 110.0, 13.0, Semibold, ON, 1.0, 60.0);
    c.text(&tf!("de {year}", "of {year}"), 294.0, 127.0, 12.0, Regular, DIM, 1.0, 60.0);
    if left == 0 {
        c.text(t("Aujourd’hui", "Today"), 16.0, 110.0, 15.0, Semibold, HOT, 0.0, 200.0);
        c.text(&name, 16.0, 127.0, 12.0, Regular, DIM, 0.0, 200.0);
        return c;
    }
    let digits = left.to_string();
    c.digits(&digits, 16, 99, 4, 3, ON);
    let x = 16.0 + digits.len() as f32 * 24.0 + 6.0;
    c.text(days_before(left), x, 110.0, 12.0, Regular, DIM, 0.0, 226.0 - x);
    c.text(&name, x, 127.0, 13.0, Semibold, ON, 0.0, 226.0 - x);
    c
}

fn days_before(left: i64) -> &'static str {
    t(if left == 1 { "jour avant" } else { "jours avant" }, if left == 1 { "day until" } else { "days until" })
}

/// Ce que la page des paramètres dit de la date choisie.
pub fn summary(today: i64, target: Option<&Target>) -> String {
    let year = agenda::date(today).0;
    match target {
        None => t("Aucune date choisie : la carte attend le 1er janvier.", "No date chosen: the card counts down to 1 January.").into(),
        Some(t) => {
            let (day, text) = (day_name(agenda::weekday(t.day)), date_text(t.day, year));
            let day = if english() { day.to_owned() } else { day.to_lowercase() };
            match t.day - today {
                ..0 => tf!("Le {day} {text} est passé : la carte attend le 1er janvier.", "{day} {text} has passed: the card counts down to 1 January."),
                0 => tf!("C’est aujourd’hui, {day} {text}.", "It is today, {day} {text}."),
                1 => tf!("Le {day} {text}, demain.", "{day} {text}, tomorrow."),
                n => tf!("Le {day} {text}, dans {n} jours.", "{day} {text}, in {n} days."),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::tests::{nothing_cut, save};
    use crate::lang::Lang;

    #[test]
    fn textes() {
        let today = agenda::days(2026, 12, 30);
        let at = |y, m, d| Some(Target { day: agenda::days(y, m, d), name: String::new() });
        assert_eq!(goal(today, 2026, None), (agenda::days(2027, 1, 1), "2027".into()));
        assert_eq!(goal(today, 2026, at(2026, 12, 29).as_ref()).1, "2027");
        assert_eq!(goal(today, 2026, at(2027, 2, 1).as_ref()).1, "1er février 2027");
        assert_eq!(summary(today, at(2027, 2, 14).as_ref()), "Le dimanche 14 février 2027, dans 46 jours.");
        assert_eq!(summary(today, at(2026, 12, 31).as_ref()), "Le jeudi 31 décembre, demain.");
        Lang::English.set();
        assert_eq!(goal(today, 2026, at(2027, 2, 1).as_ref()).1, "1 February 2027");
        assert_eq!(summary(today, at(2027, 2, 14).as_ref()), "Sunday 14 February 2027, in 46 days.");
    }

    #[test]
    fn apercus() {
        for lang in Lang::ALL {
            lang.set();
            let june = agenda::days(2026, 6, 10);
            let to = |day, name: &str| Some(Target { day, name: name.into() });
            let list = [
                ("sans", june, None),
                ("vacances", june, to(june + 51, t("les vacances", "the holidays"))),
                ("demain", june, to(june + 1, "")),
                ("jour", june, to(june, t("les vacances", "the holidays"))),
                ("loin", agenda::days(2028, 1, 1), to(agenda::days(2030, 9, 28), "")),
                ("fin", agenda::days(2028, 12, 31), None),
                ("long", june, to(june + 200, "Un nom franchement interminable")),
            ];
            for (name, today, target) in &list {
                for wide in [false, true] {
                    save(&format!("annee-{name}-{}", 1 + i32::from(wide)), &draw(*today, target.as_ref(), wide));
                }
            }
            nothing_cut(&["interminable", "28 septembre 2030", "28 September 2030"]);
        }
    }
}
