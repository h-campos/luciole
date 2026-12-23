//! Paramètres choisis dans la fenêtre, gardés dans un petit fichier lisible : `%LOCALAPPDATA%\Luciole\parametres.txt`.
//! Les liens d'agenda restent à part, dans `agenda.txt`.

use crate::{COUNT, data_dir};

/// Nom de chaque carte, dans l'ordre de `LAYOUT` ; sert aussi dans le fichier.
pub const NAMES: [&str; COUNT] = ["Musique", "Heure", "Météo", "Agenda", "Notifications", "GitHub", "Claude"];
/// Applications dont on peut taire les notifications, dans l'ordre de leurs logos, puis toutes les autres.
pub const APPS: [&str; 4] = ["Discord", "Slack", "Teams", "Autres applications"];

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
    pub muted: [bool; APPS.len()],
    /// Aucune tant qu'elle n'est pas choisie.
    pub city: Option<City>,
    /// Compte GitHub à suivre ; vide pour celui qui est connecté.
    pub github: String,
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
                "cachées" => s.hidden = NAMES.map(named),
                "muettes" => s.muted = APPS.map(named),
                "github" if valid_login(value) => s.github = value.into(),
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
        let lines = [
            ("cachées", list(&NAMES, &self.hidden)),
            ("muettes", list(&APPS, &self.muted)),
            ("ville", city),
            ("github", self.github.clone()),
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
        (s.hidden[0], s.hidden[6], s.muted[3]) = (true, true, true);
        s.city = Some(City { name: "L’Haÿ-les-Roses".into(), region: "Val-de-Marne, France".into(), latitude: 48.78, longitude: 2.33 });
        s.github = "un-compte".into();
        (s.welcomed, s.announced) = (true, "1.2.0".into());
        assert_eq!(Settings::parse(&s.write()), s);
    }

    #[test]
    fn fichier_abime() {
        assert_eq!(Settings::parse(""), Settings::default());
        assert_eq!(Settings::parse("ville = 95 | 0 | X | Y\nville = a | b\ngithub = pas valide\ncachées = Inconnue\nn’importe quoi"), Settings::default());
        let s = Settings { city: Some(City { name: "a|b\nc".into(), region: String::new(), latitude: 1.0, longitude: 2.0 }), ..Default::default() };
        assert_eq!(Settings::parse(&s.write()).city.unwrap().name, "a b c");
    }
}
