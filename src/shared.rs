//! Une valeur lue partout dans le programme, comme la langue ou la taille d'affichage.
//! Les tests tournent en parallèle : chacun de leurs fils a la sienne.

#[cfg(not(test))]
pub struct Shared(std::sync::atomic::AtomicU32);

#[cfg(not(test))]
impl Shared {
    pub const fn new(value: u32) -> Self {
        Self(std::sync::atomic::AtomicU32::new(value))
    }

    pub fn get(&self) -> u32 {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn replace(&self, value: u32) -> u32 {
        self.0.swap(value, std::sync::atomic::Ordering::Relaxed)
    }
}

macro_rules! shared {
    ($name:ident = $value:expr) => {
        #[cfg(not(test))]
        static $name: crate::shared::Shared = crate::shared::Shared::new($value);
        #[cfg(test)]
        thread_local!(static $name: std::cell::Cell<u32> = const { std::cell::Cell::new($value) });
    };
}
pub(crate) use shared;
