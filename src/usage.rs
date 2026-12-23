//! Usage de Claude, demandé à Claude Code lui-même : `claude -p /usage` n'envoie aucun message et ne coûte rien.
//! La connexion reste l'affaire de Claude Code, aucun jeton ne passe par ce programme.

use std::path::PathBuf;
use std::process::Command;
use std::time::SystemTime;

use crate::{agenda, data_dir, feeds, local_minutes};

/// Part consommée (%) et remise à zéro (minutes locales), pour la session de 5 h puis la semaine.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Usage {
    pub session: Option<(u32, i64)>,
    pub week: Option<(u32, i64)>,
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default())
}

/// Claude Code réécrit ce fichier dès qu'il travaille : s'il n'a pas bougé, inutile de redemander.
pub fn activity() -> Option<SystemTime> {
    std::fs::metadata(home().join(".claude.json")).ok()?.modified().ok()
}

/// Dernier relevé, pour ne pas démarrer sur une carte vide.
pub fn load() -> Usage {
    let text = std::fs::read_to_string(data_dir().join("claude.txt")).unwrap_or_default();
    let f: Vec<&str> = text.split_whitespace().collect();
    let part = |i: usize| Some((f.get(i)?.parse().ok()?, f.get(i + 1)?.parse().ok()?));
    Usage { session: part(0), week: part(2) }
}

fn save(u: &Usage) {
    let part = |w: Option<(u32, i64)>| w.map_or("- -".into(), |(p, r)| format!("{p} {r}"));
    _ = std::fs::create_dir_all(data_dir());
    _ = std::fs::write(data_dir().join("claude.txt"), format!("{} {}", part(u.session), part(u.week)));
}

pub fn read() -> Option<Usage> {
    let own = home().join(".local\\bin\\claude.exe");
    let mut command = Command::new(if own.is_file() { own } else { "claude".into() });
    // Sans réglages, extensions ni outils : seulement la réponse à /usage, et aucune trace dans l'historique.
    command.args(["-p", "/usage", "--no-session-persistence", "--setting-sources", "", "--strict-mcp-config", "--tools", ""]).current_dir(home());
    let usage = parse(&String::from_utf8_lossy(&feeds::output(command)?), local_minutes())?;
    if usage != load() {
        save(&usage);
    }
    Some(usage)
}

/// Lit « Current session: 3% used · … · resets Dec 23, 4:40pm (Europe/Paris) ». `None` si la réponse a changé de forme.
fn parse(text: &str, now: i64) -> Option<Usage> {
    let window = |name: &str| {
        let line = text.lines().find_map(|l| l.trim().strip_prefix(name))?;
        let percent = line.split('%').next()?.trim().parse().ok()?;
        // Sans heure de remise à zéro, la fenêtre n'a pas commencé : le chiffre vaut jusqu'au prochain relevé.
        let reset = line.split("resets ").nth(1).and_then(|r| moment(r.split(" (").next()?, now)).unwrap_or(i64::MAX);
        Some((percent, reset))
    };
    let usage = Usage { session: window("Current session:"), week: window("Current week (all models):") };
    (usage != Usage::default()).then_some(usage)
}

/// « Dec 23, 4:40pm », « Dec 24, 4am » ou « 4:40pm », dans l'année qui tombe le plus près de maintenant.
fn moment(s: &str, now: i64) -> Option<i64> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (day, time) = s.trim().rsplit_once(", ").map_or((None, s.trim()), |(d, t)| (Some(d), t));
    let (clock, afternoon) = time.strip_suffix("pm").map(|t| (t, true)).or_else(|| time.strip_suffix("am").map(|t| (t, false)))?;
    let (h, m) = clock.split_once(':').unwrap_or((clock, "0"));
    let minutes = (h.trim().parse::<i64>().ok()? % 12 + if afternoon { 12 } else { 0 }) * 60 + m.parse::<i64>().ok()?;
    let today = now.div_euclid(1440);
    let Some((month, d)) = day.and_then(|d| d.split_once(' ')) else {
        let at = today * 1440 + minutes;
        return Some(if at < now { at + 1440 } else { at });
    };
    let month = MONTHS.iter().position(|m| month.starts_with(m))? as i64 + 1;
    let d = d.trim().parse().ok()?;
    let year = agenda::date(today).0;
    (year - 1..=year + 1).map(|y| agenda::days(y, month, d) * 1440 + minutes).min_by_key(|t| (t - now).abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i64, m: i64, d: i64, h: i64, min: i64) -> i64 {
        agenda::days(y, m, d) * 1440 + h * 60 + min
    }

    #[test]
    fn reponse_de_claude_code() {
        let now = at(2026, 12, 23, 12, 47);
        let text = "You are currently using your subscription\n\nCurrent session: 3% used · 1h 7m of 5h · resets Dec 23, 4:40pm (Europe/Paris)\nCurrent week (all models): 41% used · day 7 of 7 · resets Dec 24, 4am (Europe/Paris)\nCurrent week (Fable): 9% used · resets Dec 24, 4am (Europe/Paris)\n";
        assert_eq!(parse(text, now), Some(Usage { session: Some((3, at(2026, 12, 23, 16, 40))), week: Some((41, at(2026, 12, 24, 4, 0))) }));
        assert_eq!(parse("Current session: 0% used\n", now), Some(Usage { session: Some((0, i64::MAX)), week: None }));
        assert_eq!(parse("Unknown command: /usage", now), None);
    }

    #[test]
    fn dates() {
        let now = at(2026, 12, 31, 23, 0);
        assert_eq!(moment("Jan 1, 12:30am", now), Some(at(2027, 1, 1, 0, 30)));
        assert_eq!(moment("12pm", now), Some(at(2027, 1, 1, 12, 0)));
        assert_eq!(moment("11:59pm", now), Some(at(2026, 12, 31, 23, 59)));
        assert_eq!(moment("bientôt", now), None);
    }
}
