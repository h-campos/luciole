//! Paramètres choisis dans la fenêtre, gardés dans un petit fichier lisible : `%LOCALAPPDATA%\Luciole\parametres.txt`.
//! Les liens d'agenda restent à part, dans `agenda.txt`.

use crate::lang::{Lang, t};
use crate::layout::Layout;
use crate::usage::{Asleep, SOURCES};
use crate::{AI, COUNT, data_dir};

/// Nom de chaque carte dans le fichier, dans l'ordre de leurs numéros. Il ne dépend pas de la langue.
pub const NAMES: [&str; COUNT] = ["Musique", "Heure", "Météo", "Agenda", "Notifications", "GitHub", "IA"];

/// Nom de cette carte à l'écran.
pub fn name(card: usize) -> &'static str {
    t(NAMES[card], ["Music", "Clock", "Weather", "Calendar", "Notifications", "GitHub", "AI"][card])
}

/// Carte qui porte ce nom dans le fichier. Jusqu'à la 1.8, l'IA était toujours Claude.
pub fn card(name: &str) -> Option<usize> {
    NAMES.iter().position(|n| *n == name).or((name == "Claude").then_some(AI))
}

#[derive(Clone, PartialEq, Debug)]
pub struct City {
    pub name: String,
    pub region: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Settings {
    pub hidden: [bool; COUNT],
    /// Où est chaque carte, et dans quel coin de l'écran.
    pub layout: Layout,
    /// Applications et sites dont les notifications ne sont pas montrées, par leur nom.
    pub muted: Vec<String>,
    /// Aucune tant qu'elle n'est pas choisie.
    pub city: Option<City>,
    /// Compte GitHub à suivre ; vide pour celui qui est connecté.
    pub github: String,
    pub asleep: Asleep,
    /// Aucune tant qu'elle n'est pas choisie : celle de Windows.
    pub lang: Option<Lang>,
    /// La présentation du premier lancement a été vue.
    pub welcomed: bool,
    /// Dernière version annoncée par une notification, pour ne le faire qu'une fois.
    pub announced: String,
}

impl Settings {
    /// `None` au tout premier lancement.
    pub fn load() -> Option<Self> {
        std::fs::read_to_string(data_dir().join("parametres.txt")).ok().map(|text| Self::parse(&text))
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(data_dir())?;
        std::fs::write(data_dir().join("parametres.txt"), self.write())
    }

    /// Une ligne absente ou illisible garde sa valeur d'origine.
    fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim())) {
            let named = |name: &str| value.split(',').any(|v| v.trim() == name);
            match key {
                "cachées" => value.split(',').filter_map(|v| card(v.trim())).for_each(|card| s.hidden[card] = true),
                "ia éteintes" => s.asleep = Asleep(SOURCES.each_ref().map(|source| named(source.name))),
                "coin" => s.layout.read_corner(value),
                "places" => s.layout.read_places(value),
                "muettes" => {
                    // Jusqu'à la 1.3, quatre noms fixes séparés par des virgules.
                    let old = value.split(", ").all(|v| ["Discord", "Slack", "Teams", "Autres applications"].contains(&v));
                    let names = value.split(if old { ',' } else { '|' }).map(str::trim);
                    s.muted = names.filter(|v| !v.is_empty() && *v != "Autres applications").map(String::from).collect();
                }
                "github" if valid_login(value) => s.github = value.into(),
                "langue" => s.lang = Lang::ALL.into_iter().find(|lang| lang.name() == value),
                "présentation" => s.welcomed = value == "vue",
                "annoncée" => s.announced = value.into(),
                "ville" => {
                    let f: Vec<&str> = value.split('|').map(str::trim).collect();
                    if let [latitude, longitude, name, region] = f[..]
                        && let (Ok(latitude), Ok(longitude)) = (latitude.parse(), longitude.parse())
                        && (-90.0..=90.0).contains(&latitude)
                        && (-180.0..=180.0).contains(&longitude)
                    {
                        s.city = Some(City { name: name.into(), region: region.into(), latitude, longitude });
                    }
                }
                _ => {}
            }
        }
        s
    }

    fn write(&self) -> String {
        let list = |names: &[&str], on: &[bool]| names.iter().zip(on).filter(|(_, on)| **on).map(|(n, _)| *n).collect::<Vec<_>>().join(", ");
        let clean = |s: &str| s.replace(['|', '\r', '\n'], " ");
        let city = self.city.as_ref().map_or(String::new(), |c| format!("{:.2} | {:.2} | {} | {}", c.latitude, c.longitude, clean(&c.name), clean(&c.region)));
        let [corner, places] = self.layout.write();
        let lines = [
            ("cachées", list(&NAMES, &self.hidden)),
            ("coin", corner),
            ("places", places),
            ("muettes", self.muted.iter().map(|m| clean(m)).collect::<Vec<_>>().join(" | ")),
            ("ville", city),
            ("github", self.github.clone()),
            ("ia éteintes", list(&SOURCES.each_ref().map(|s| s.name), &self.asleep.0)),
            ("langue", self.lang.map_or("", Lang::name).into()),
            ("présentation", if self.welcomed { "vue" } else { "" }.into()),
            ("annoncée", self.announced.clone()),
        ];
        lines.iter().map(|(key, value)| format!("{key} = {value}\n")).collect()
    }
}

/// Les règles de GitHub : lettres, chiffres et tirets, 39 caractères au plus. Vide : le compte connecté.
pub fn valid_login(s: &str) -> bool {
    s.len() <= 39 && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour() {
        let mut s = Settings::default();
        assert_eq!(Settings::parse(&s.write()), s);
        (s.hidden[0], s.hidden[6]) = (true, true);
        s.muted = vec!["Discord".into(), "Machin, Truc & Cie".into()];
        s.city = Some(City { name: "L’Haÿ-les-Roses".into(), region: "Val-de-Marne, France".into(), latitude: 48.78, longitude: 2.33 });
        s.github = "un-compte".into();
        s.layout = s.layout.resize([true; COUNT], (11, 6), 1, true).corner([true; COUNT], (11, 6), true, false);
        (s.welcomed, s.announced, s.lang) = (true, "1.2.0".into(), Some(Lang::English));
        s.asleep = Asleep([false; SOURCES.len()]);
        assert_eq!(Settings::parse(&s.write()), s);
        (s.asleep.0[0], s.asleep.0[7]) = (true, true);
        assert_eq!(Settings::parse(&s.write()), s);
    }

    #[test]
    fn fichier_abime() {
        assert_eq!(Settings::parse(""), Settings::default());
        assert_eq!(Settings::parse("muettes = Discord, Teams, Autres applications").muted, ["Discord", "Teams"]);
        assert_eq!(Settings::parse("ville = 95 | 0 | X | Y\nville = a | b\ngithub = pas valide\ncachées = Inconnue\nn’importe quoi"), Settings::default());
        let old = Settings::parse("cachées = Musique, Claude\nplaces = Claude 1 1 2 | Heure 0 0 1");
        assert!(old.hidden[AI] && old.hidden[0] && old.layout.places[AI].wide);
        assert_eq!(old.asleep, Asleep::default());
        let s = Settings { city: Some(City { name: "a|b\nc".into(), region: String::new(), latitude: 1.0, longitude: 2.0 }), ..Default::default() };
        assert_eq!(Settings::parse(&s.write()).city.unwrap().name, "a b c");
    }
}
