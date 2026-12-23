//! Paramètres choisis dans la fenêtre, gardés dans un petit fichier lisible : `%LOCALAPPDATA%\Luciole\parametres.txt`.
//! Les liens d'agenda restent à part, dans `agenda.txt`.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, PCWSTR, w};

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

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    pub hidden: [bool; COUNT],
    pub muted: [bool; APPS.len()],
    pub city: City,
    /// Compte GitHub à suivre ; vide pour celui qui est connecté.
    pub github: String,
}

impl Default for Settings {
    fn default() -> Self {
        let city = City { name: "Bressuire".into(), region: "Deux-Sèvres, France".into(), latitude: 46.84, longitude: -0.49 };
        Self { hidden: [false; COUNT], muted: [false; APPS.len()], city, github: String::new() }
    }
}

impl Settings {
    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(data_dir().join("parametres.txt")).unwrap_or_default())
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
                "ville" => {
                    let f: Vec<&str> = value.split('|').map(str::trim).collect();
                    if let [latitude, longitude, name, region] = f[..]
                        && let (Ok(latitude), Ok(longitude)) = (latitude.parse(), longitude.parse())
                        && (-90.0..=90.0).contains(&latitude)
                        && (-180.0..=180.0).contains(&longitude)
                    {
                        s.city = City { name: name.into(), region: region.into(), latitude, longitude };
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
        let c = &self.city;
        format!(
            "cachées = {}\nmuettes = {}\nville = {:.2} | {:.2} | {} | {}\ngithub = {}\n",
            list(&NAMES, &self.hidden), list(&APPS, &self.muted), c.latitude, c.longitude, clean(&c.name), clean(&c.region), self.github
        )
    }
}

/// Les règles de GitHub : lettres, chiffres et tirets, 39 caractères au plus. Vide : le compte connecté.
pub fn valid_login(s: &str) -> bool {
    s.len() <= 39 && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Là où le Gestionnaire des tâches note qu'un programme de démarrage a été désactivé : premier octet impair.
const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
const VALUE: PCWSTR = w!("Luciole");

pub fn startup() -> bool {
    let mut state = [0u8; 12];
    let mut size = state.len() as u32;
    unsafe {
        _ = RegGetValueW(HKEY_CURRENT_USER, APPROVED, VALUE, RRF_RT_REG_BINARY, None, Some(state.as_mut_ptr() as _), Some(&mut size));
        RegGetValueW(HKEY_CURRENT_USER, RUN, VALUE, RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS && state[0] & 1 == 0
    }
}

pub fn set_startup(on: bool) {
    unsafe {
        if !on {
            _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, VALUE);
        } else if let Ok(exe) = std::env::current_exe() {
            let command = HSTRING::from(format!("\"{}\"", exe.display()));
            _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, VALUE, REG_SZ.0, Some(command.as_ptr() as _), (command.len() as u32 + 1) * 2);
            _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, VALUE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour() {
        let mut s = Settings::default();
        assert_eq!(Settings::parse(&s.write()), s);
        (s.hidden[0], s.hidden[6], s.muted[3]) = (true, true, true);
        s.city = City { name: "L’Haÿ-les-Roses".into(), region: "Val-de-Marne, France".into(), latitude: 48.78, longitude: 2.33 };
        s.github = "un-compte".into();
        assert_eq!(Settings::parse(&s.write()), s);
    }

    #[test]
    fn fichier_abime() {
        assert_eq!(Settings::parse(""), Settings::default());
        assert_eq!(Settings::parse("ville = 95 | 0 | X | Y\nville = a | b\ngithub = pas valide\ncachées = Inconnue\nn’importe quoi"), Settings::default());
        let s = Settings { city: City { name: "a|b\nc".into(), ..Settings::default().city }, ..Default::default() };
        assert_eq!(Settings::parse(&s.write()).city.name, "a b c");
    }
}
