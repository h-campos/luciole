//! Le PC lui-même : la charge du processeur et de la mémoire, et le niveau des batteries.
//! Tout vient de quelques appels à Windows, sans service, sans pilote et sans droits particuliers.

use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::{DEVPKEY_Device_ContainerId, DEVPKEY_NAME, DEVPROPTYPE};
use windows::Win32::Foundation::{DEVPROPKEY, FILETIME};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::{GUID, HSTRING, PCWSTR};

use crate::cards::{bar, card, message, meter, percent, rows};
use crate::draw::{Canvas, DIM, HOT, OFF, ON, Weight::*};
use crate::lang::{t, tf};

/// Relevés gardés pour le petit graphique.
const PAST: usize = 17;
/// Au-delà, la carte le signale en orange.
const BUSY: u32 = 90;

/// Les derniers relevés, du plus ancien au plus récent.
#[derive(Clone, Default)]
pub struct Load {
    /// Temps d'inactivité et temps total du processeur au dernier relevé.
    last: Option<(u64, u64)>,
    count: usize,
    cpu: [u8; PAST],
    memory: [u8; PAST],
    /// Mémoire utilisée et totale, en Mo.
    used: u64,
    total: u64,
}

impl Load {
    /// Le premier appel ne donne qu'un point de départ : la charge se mesure entre deux relevés.
    pub fn sample(&mut self) {
        let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
        let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe {
            _ = GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user));
            _ = GlobalMemoryStatusEx(&mut memory);
        }
        let time = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        // Le temps « noyau » de Windows comprend l'inactivité.
        self.push(time(idle), time(kernel) + time(user), memory.dwMemoryLoad, (memory.ullTotalPhys - memory.ullAvailPhys) >> 20, memory.ullTotalPhys >> 20);
    }

    fn push(&mut self, idle: u64, all: u64, load: u32, used: u64, total: u64) {
        if let Some((old_idle, old_all)) = self.last.replace((idle, all)) {
            let (rest, all) = (idle.saturating_sub(old_idle), all.saturating_sub(old_all).max(1));
            let busy = 100 - (rest.min(all) * 100 + all / 2) / all;
            for (list, new) in [(&mut self.cpu, busy as u8), (&mut self.memory, load.min(100) as u8)] {
                list.rotate_left(1);
                list[PAST - 1] = new;
            }
            self.count = (self.count + 1).min(PAST);
        }
        (self.used, self.total) = (used, total);
    }

    pub fn started(&self) -> bool {
        self.last.is_some()
    }

    pub fn ready(&self) -> bool {
        self.count > 0
    }

    /// « 7,5 sur 16 Go » : la mémoire installée se compte en nombres ronds.
    fn memory_text(&self) -> String {
        let used = self.used as f64 / 1024.0;
        let used = if used < 10.0 { format!("{used:.1}").replace('.', t(",", ".")) } else { format!("{used:.0}") };
        tf!("{used} sur {} Go", "{used} of {} GB", (self.total + 512) / 1024)
    }

    pub fn draw(&self, wide: bool) -> Canvas {
        let mut c = card(wide);
        let known = &self.cpu[PAST - self.count..];
        let peak = known.iter().max().map_or(String::new(), |p| tf!("pic {}", "peak {}", percent(u32::from(*p))));
        let halves = [(t("Processeur", "Processor"), &self.cpu, peak), (t("Mémoire", "Memory"), &self.memory, if self.ready() { self.memory_text() } else { String::new() })];
        for (i, (name, list, detail)) in halves.iter().enumerate() {
            let now = u32::from(list[PAST - 1]);
            let color = if now >= BUSY { HOT } else { ON };
            if !wide {
                let top = 16.0 + i as f32 * 62.0;
                let value = if self.ready() { percent(now) } else { "--".into() };
                meter(&mut c, 16.0, top, 116.0, 62.0, name, &value, color, Some(now));
                c.text(detail, 16.0, top + 44.0, 11.0, Regular, DIM, 0.0, 116.0);
                continue;
            }
            let x = 16.0 + i as f32 * 150.0;
            c.text(name, x, 27.0, 13.0, Semibold, ON, 0.0, 128.0);
            let digits = if self.ready() { now.to_string() } else { "--".into() };
            c.digits(&digits, x as i32, 38, 4, 3, if self.ready() { color } else { OFF });
            if self.ready() {
                c.text("%", x + digits.len() as f32 * 24.0, 65.0, 12.0, Regular, DIM, 0.0, 20.0);
            }
            // À 100 %, les chiffres prennent toute la largeur, et le détail n'apprend plus rien.
            if digits.len() < 3 {
                c.text(detail, x + 128.0, 65.0, 11.0, Regular, DIM, 1.0, 70.0);
            }
            for (column, value) in list.iter().enumerate() {
                let high = (usize::from(*value) * 6).div_ceil(100).max(1);
                for row in 0..6 {
                    let seen = column >= PAST - self.count;
                    let (r, color) = match row + 1 {
                        n if !seen || n > high => (0.8, OFF),
                        n if n == high && column == PAST - 1 => (2.4, HOT),
                        n if n == high => (2.1, ON),
                        _ => (1.8, 0x4a4a51),
                    };
                    c.disc(x + 2.4 + column as f32 * 7.7, 131.0 - row as f32 * 9.2, r, color);
                }
            }
        }
        c
    }

    /// Relevés d'exemple, pour la présentation.
    pub fn example() -> Self {
        let mut load = Self::default();
        load.push(0, 0, 0, 0, 0);
        let (mut idle, mut all) = (0, 0);
        for (cpu, memory) in [9, 12, 30, 22, 15, 11, 9, 18, 45, 62, 38, 21, 14, 12, 10, 17, 12].into_iter().zip([41, 41, 42, 42, 42, 43, 45, 45, 46, 48, 48, 47, 47, 47, 47, 47, 47]) {
            (idle, all) = (idle + 100 - cpu, all + 100);
            load.push(idle, all, memory, 7_700, 16_384);
        }
        load
    }
}

/// Une batterie, et ce qu'on sait d'elle.
#[derive(Clone, PartialEq, Debug)]
pub struct Battery {
    /// Vide pour le PC lui-même.
    pub name: String,
    pub level: u8,
    pub plugged: bool,
    /// Minutes restantes, si Windows les connaît.
    pub left: Option<u32>,
}

impl Battery {
    fn name(&self) -> &str {
        if self.name.is_empty() { t("Ce PC", "This PC") } else { &self.name }
    }

    /// Part, couleur et détail affichés.
    fn state(&self) -> (u32, u32, String) {
        let low = self.level <= 20 && !self.plugged;
        let detail = match self.left {
            _ if self.plugged && self.level >= 100 => t("chargée", "fully charged").into(),
            _ if self.plugged => t("branché", "plugged in").into(),
            _ if low => t("à recharger", "recharge soon").into(),
            Some(m @ ..60) => tf!("encore {m} min", "{m} min left"),
            Some(m) => tf!("encore {} h {:02}", "{} h {:02} left", m / 60, m % 60),
            None => String::new(),
        };
        (u32::from(self.level), if low { HOT } else { ON }, detail)
    }
}

/// Toutes les batteries lisibles en ce moment : celle du PC, puis les appareils Bluetooth connectés.
pub fn batteries() -> Vec<Battery> {
    let mut status = SYSTEM_POWER_STATUS::default();
    let read = unsafe { GetSystemPowerStatus(&mut status) }.is_ok();
    // 128 : pas de batterie. 255 : niveau inconnu.
    let own = (read && status.BatteryFlag != 255 && status.BatteryFlag & 128 == 0 && status.BatteryLifePercent <= 100).then(|| Battery {
        name: String::new(),
        level: status.BatteryLifePercent,
        plugged: status.ACLineStatus == 1,
        left: (status.BatteryLifeTime != u32::MAX).then_some(status.BatteryLifeTime / 60),
    });
    own.into_iter().chain(gather(["BTHENUM", "BTHLE"].into_iter().flat_map(nodes))).collect()
}

/// Un appareil Bluetooth se présente à Windows en plusieurs morceaux, liés par le même identifiant.
struct Node {
    device: u128,
    /// Le morceau qui porte le vrai nom et l'état de la connexion.
    main: bool,
    name: String,
    level: Option<u8>,
    connected: Option<bool>,
}

fn nodes(bus: &str) -> Vec<Node> {
    /// Niveau et connexion d'un appareil Bluetooth : Windows les tient à jour, sans leur donner de nom public.
    const LEVEL: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };
    const CONNECTED: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x83da6326_97a6_4088_9453_a1923f573b29), pid: 15 };
    let (bus, mut size) = (HSTRING::from(bus), 0);
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut size, &bus, flags) != CR_SUCCESS || size < 2 {
            return Vec::new();
        }
        let mut list = vec![0u16; size as usize];
        if CM_Get_Device_ID_ListW(&bus, &mut list, flags) != CR_SUCCESS {
            return Vec::new();
        }
        let read = |id: &[u16]| {
            let (mut node, id) = (0, id.iter().copied().chain([0]).collect::<Vec<u16>>());
            if CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
                return None;
            }
            let wide = property(node, &DEVPKEY_NAME).unwrap_or_default();
            let name: Vec<u16> = wide.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|c| *c != 0).collect();
            Some(Node {
                device: u128::from_le_bytes(property(node, &DEVPKEY_Device_ContainerId)?.try_into().ok()?),
                main: String::from_utf16_lossy(&id).to_uppercase().contains("\\DEV_"),
                name: String::from_utf16_lossy(&name),
                level: property(node, &LEVEL).and_then(|v| v.first().copied()).filter(|v| *v <= 100),
                connected: property(node, &CONNECTED).and_then(|v| v.first().map(|b| *b != 0)),
            })
        };
        list.split(|c| *c == 0).filter(|id| !id.is_empty()).filter_map(read).collect()
    }
}

fn property(node: u32, key: &DEVPROPKEY) -> Option<Vec<u8>> {
    let (mut kind, mut buffer, mut size) = (DEVPROPTYPE::default(), [0u8; 512], 512);
    let done = unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, Some(buffer.as_mut_ptr()), &mut size, 0) };
    (done == CR_SUCCESS).then(|| buffer[..size as usize].to_vec())
}

/// Une batterie par appareil connecté qui donne son niveau, dans l'ordre des noms.
fn gather(nodes: impl Iterator<Item = Node>) -> Vec<Battery> {
    let mut devices: Vec<Node> = Vec::new();
    for node in nodes {
        let Some(known) = devices.iter_mut().find(|d| d.device == node.device) else {
            devices.push(node);
            continue;
        };
        known.level = known.level.or(node.level);
        if node.main && !known.main {
            (known.main, known.name) = (true, node.name);
        }
        // Un appareil à la fois classique et basse consommation : il suffit qu'un des deux soit connecté.
        known.connected = known.connected.into_iter().chain(node.connected).reduce(|a, b| a || b);
    }
    let mut list: Vec<Battery> = devices.into_iter().filter(|d| d.connected != Some(false) && !d.name.is_empty()).filter_map(|d| Some(Battery { level: d.level?, name: d.name, plugged: false, left: None })).collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

fn alone(c: &mut Canvas, x: f32, w: f32, one: &Battery) {
    let (part, color, detail) = one.state();
    let digits = part.to_string();
    c.text(one.name(), x, 27.0, 13.0, Semibold, ON, 0.0, w);
    c.digits(&digits, x as i32, 42, 5, 4, color);
    c.text("%", x + digits.len() as f32 * 30.0 + 1.0, 76.0, 13.0, Regular, DIM, 0.0, 20.0);
    bar(c, x, 98.0, w, 2.3, Some(part), color);
    c.text(&detail, x, 124.0, 12.0, Regular, if color == HOT { HOT } else { DIM }, 0.0, w);
}

pub fn draw(list: &[Battery], wide: bool) -> Canvas {
    let mut c = card(wide);
    let w = if wide { 278.0 } else { 116.0 };
    match list {
        [] => message(&mut c, t("Aucune batterie", "No battery"), t("Connecte un appareil Bluetooth.", "Connect a Bluetooth device.")),
        // Seule, ou à deux sur une carte large, elles se lisent de loin.
        [one] => alone(&mut c, 16.0, w, one),
        [one, two] if wide => {
            alone(&mut c, 16.0, 128.0, one);
            alone(&mut c, 166.0, 128.0, two);
        }
        _ => {
            let list = &list[..list.len().min(if wide { 8 } else { 4 })];
            let (per, pitch, first) = rows(list.len(), wide);
            for (i, one) in list.iter().enumerate() {
                let (part, color, detail) = one.state();
                let (x, w) = if wide { (16.0 + (i / per) as f32 * 150.0, 128.0) } else { (16.0, 116.0) };
                let top = first + (i % per) as f32 * pitch;
                meter(&mut c, x, top, w, pitch, one.name(), &percent(part), color, Some(part));
                if pitch > 60.0 {
                    c.text(&detail, x, top + 44.0, 11.0, Regular, if color == HOT { HOT } else { DIM }, 0.0, w);
                }
            }
        }
    }
    c
}

/// Appareils d'exemple, pour la présentation.
pub fn example() -> Vec<Battery> {
    let one = |name: &str, level, left| Battery { name: name.into(), level, plugged: false, left };
    vec![one("", 82, Some(310)), one(t("Casque", "Headset"), 64, None), one(t("Souris", "Mouse"), 18, None), one(t("Manette", "Controller"), 45, None)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::tests::{nothing_cut, save};
    use crate::lang::Lang;

    #[test]
    fn charge() {
        let mut load = Load::default();
        load.push(1_000, 2_000, 40, 6_000, 16_300);
        assert!(!load.ready());
        load.push(1_300, 2_400, 47, 7_700, 16_300);
        assert_eq!((load.count, load.cpu[PAST - 1], load.memory[PAST - 1], load.memory_text().as_str()), (1, 25, 47, "7,5 sur 16 Go"));
        // Deux relevés au même instant, ou un compteur qui recule, ne font rien exploser.
        load.push(1_300, 2_400, 47, 27_000, 32_600);
        load.push(0, 0, 200, 27_000, 32_600);
        assert_eq!((load.cpu[PAST - 1], load.memory[PAST - 1], load.memory_text().as_str()), (100, 100, "26 sur 32 Go"));
        (0..40).for_each(|_| load.push(0, 0, 1, 1, 1));
        assert_eq!(load.count, PAST);
    }

    /// Les vrais appels à Windows répondent, et des valeurs possibles.
    #[test]
    fn vrai_pc() {
        let mut load = Load::default();
        load.sample();
        std::thread::sleep(std::time::Duration::from_millis(60));
        load.sample();
        assert!(load.ready() && load.total > 500 && load.used < load.total && load.memory[PAST - 1] > 0);
        assert!(batteries().iter().all(|b| b.level <= 100));
    }

    #[test]
    fn appareils() {
        let node = |device, main, name: &str, level, connected| Node { device, main, name: name.into(), level, connected };
        let found = gather([
            node(1, false, "WH-1000XM4 Hands-Free AG", Some(70), None),
            node(1, true, "WH-1000XM4", None, Some(true)),
            node(2, true, "Vieille souris", Some(30), Some(false)),
            node(3, true, "Manette", Some(15), Some(true)),
            node(4, true, "Clavier sans niveau", None, Some(true)),
            node(5, true, "Double", None, Some(false)),
            node(5, true, "Double", Some(55), Some(true)),
        ].into_iter());
        assert_eq!(found.iter().map(|b| (b.name.as_str(), b.level)).collect::<Vec<_>>(), [("Double", 55), ("Manette", 15), ("WH-1000XM4", 70)]);
    }

    #[test]
    fn apercus() {
        for lang in Lang::ALL {
            lang.set();
            let mut full = Load::example();
            full.push(0, u64::MAX / 200, 100, 65_000, 65_536);
            let every: Vec<Battery> = example().into_iter().chain((0..5).map(|i| Battery { name: format!("Appareil au nom interminable {i}"), level: 100 - i * 20, plugged: i == 0, left: None })).collect();
            let alone = |level, plugged, left| vec![Battery { name: String::new(), level, plugged, left }];
            for wide in [false, true] {
                let put = |name: &str, c: Canvas| save(&format!("{name}-{}", 1 + i32::from(wide)), &c);
                put("pc-attente", Load::default().draw(wide));
                put("pc-plein", full.draw(wide));
                put("pc", Load::example().draw(wide));
                (0..=every.len()).for_each(|n| put(&format!("batteries-{n}"), draw(&every[..n], wide)));
                put("batteries-basse", draw(&alone(9, false, Some(25)), wide));
                put("batteries-pleine", draw(&alone(100, true, None), wide));
            }
            nothing_cut(&["interminable"]);
        }
    }

    /// Ce que coûtent les relevés : `cargo test --release -- --ignored cout --nocapture`.
    #[test]
    #[ignore]
    fn cout() {
        let time = |what: &str, n: u32, mut act: Box<dyn FnMut()>| {
            act();
            let start = std::time::Instant::now();
            (0..n).for_each(|_| act());
            println!("{what} : {:.3} ms", start.elapsed().as_secs_f64() * 1000.0 / f64::from(n));
        };
        let (mut load, full) = (Load::default(), Load::example());
        time("relevé du PC", 200, Box::new(move || load.sample()));
        time("carte PC", 200, Box::new(move || _ = full.draw(false)));
        time("batteries", 20, Box::new(|| _ = batteries()));
    }
}
