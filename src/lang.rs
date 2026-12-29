//! Langue de Luciole. Les deux versions d'un texte sont écrites côte à côte, là où il sert : rien à charger, rien à chercher.

use windows::Win32::Globalization::GetUserDefaultUILanguage;

use crate::shared::shared;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lang {
    French,
    English,
}

/// Un même texte, en français puis en anglais.
pub type Both = (&'static str, &'static str);

impl Lang {
    pub const ALL: [Self; 2] = [Self::French, Self::English];

    /// Dans sa propre langue ; sert aussi dans le fichier des paramètres.
    pub fn name(self) -> &'static str {
        ["Français", "English"][self as usize]
    }

    /// Celle de Windows, ou l'anglais pour tous ceux qui n'ont pas le français.
    pub fn system() -> Self {
        const FRENCH: u16 = 0x0c;
        if unsafe { GetUserDefaultUILanguage() } & 0x3ff == FRENCH { Self::French } else { Self::English }
    }

    pub fn now() -> Self {
        if english() { Self::English } else { Self::French }
    }

    pub fn set(self) {
        LANG.replace(self as u32);
    }
}

shared!(LANG = Lang::French as u32);

pub fn english() -> bool {
    LANG.get() == Lang::English as u32
}

/// Ce qui convient à la langue choisie.
pub fn t<T>(fr: T, en: T) -> T {
    if english() { en } else { fr }
}

pub fn say(both: Both) -> &'static str {
    t(both.0, both.1)
}

/// `format!` avec un modèle par langue.
macro_rules! tf {
    ($french:literal, $english:literal $(, $value:expr)* $(,)?) => {
        if $crate::lang::english() { format!($english $(, $value)*) } else { format!($french $(, $value)*) }
    };
}
pub(crate) use tf;
