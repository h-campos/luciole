//! Applications qui envoient des notifications : leur nom, leur icône, et la liste de celles de ce PC.
//! Windows garde la trace de chacune ; le menu Démarrer dit lesquelles sont encore installées et comment elles s'appellent.

use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use windows::Win32::Foundation::{ERROR_SUCCESS, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY, SIIGBF_ICONONLY};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, w};

use crate::draw::Logo;
use crate::{data_dir, feeds};

const SEEN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings");
/// Option du second processus.
pub const ASK: &str = "--applications";
/// Au-delà, les noms les plus anciens sont oubliés.
const KEPT: usize = 40;

#[derive(Clone, PartialEq, Debug)]
pub struct App {
    pub name: String,
    pub logo: Logo,
    /// Ses notifications sont coupées dans Windows : Luciole ne les reçoit pas.
    pub blocked: bool,
}

/// Les applications déjà lues, avec leur identifiant.
/// Interroger le menu Démarrer charge plusieurs Mo de Windows, qui ne se libèrent plus : un second processus, qui s'arrête aussitôt, s'en charge.
#[derive(Default)]
pub struct Names {
    known: Vec<(String, App)>,
    missing: Vec<String>,
}

impl Names {
    /// Nom et icône dans le menu Démarrer ; `None` si l'application n'y est pas.
    pub fn get(&mut self, id: &str) -> Option<(String, Logo)> {
        let find = |known: &[(String, App)]| known.iter().find(|(i, _)| i == id).map(|(_, a)| (a.name.clone(), a.logo.clone()));
        if let Some(found) = find(&self.known) {
            return Some(found);
        }
        if self.missing.iter().any(|m| m == id) {
            return None;
        }
        self.read();
        let found = find(&self.known);
        if found.is_none() {
            self.missing.push(id.to_owned());
        }
        found
    }

    /// Les applications de ce PC qui ont déjà envoyé une notification.
    /// D'abord les sites et les applications absentes du menu Démarrer, que seul le passage d'une notification fait connaître.
    pub fn list(&mut self) -> Vec<App> {
        self.read();
        let mut apps: Vec<App> = remembered().into_iter().map(|name| App { logo: Logo::of(&name), name, blocked: false }).collect();
        for (_, app) in &self.known {
            if app.name != "Luciole" && apps.iter().all(|a| a.name != app.name) {
                apps.push(app.clone());
            }
        }
        apps
    }

    fn read(&mut self) {
        let Ok(exe) = std::env::current_exe() else { return };
        let mut command = Command::new(exe);
        command.arg(ASK);
        if let Some(out) = feeds::output(command) {
            self.known = String::from_utf8_lossy(&out).lines().filter_map(decode).collect();
        }
    }
}

/// Le travail du second processus : écrit la liste, une application par ligne.
pub fn print() {
    unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
    let lines: String = scan().iter().map(encode).collect();
    _ = std::io::stdout().write_all(lines.as_bytes());
}

fn encode((id, app): &(String, App)) -> String {
    let logo = match &app.logo {
        Logo::Icon(mask) => mask.iter().map(|m| format!("{m:02x}")).collect(),
        _ => String::new(),
    };
    format!("{}\t{logo}\t{id}\t{}\n", app.blocked as u8, app.name)
}

fn decode(line: &str) -> Option<(String, App)> {
    let mut parts = line.splitn(4, '\t');
    let (blocked, mask, id, name) = (parts.next()? == "1", parts.next()?, parts.next()?, parts.next()?);
    let mask: Vec<u8> = mask.as_bytes().chunks(2).filter_map(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()).collect();
    let logo = <[u8; 225]>::try_from(mask).map_or_else(|_| Logo::of(name), |mask| Logo::Icon(Arc::new(mask)));
    Some((id.into(), App { name: name.into(), logo, blocked }))
}

/// La plus récente d'abord, celles que Windows bloque à la fin.
fn scan() -> Vec<(String, App)> {
    let mut senders = unsafe { senders() };
    senders.sort_by_key(|(_, blocked, last)| (*blocked, -last));
    let named = |(id, blocked, _): (String, bool, i64)| {
        let (name, logo) = unsafe { menu(&id) }?;
        Some((id, App { name, logo, blocked }))
    };
    senders.into_iter().filter_map(named).collect()
}

fn file() -> PathBuf {
    data_dir().join("applications.txt")
}

fn remembered() -> Vec<String> {
    std::fs::read_to_string(file()).unwrap_or_default().lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()
}

/// Retient le nom d'un site ou d'une application que Windows ne sait pas nommer hors de ses notifications.
pub fn remember(name: &str) {
    let mut names = remembered();
    if !name.trim().is_empty() && names.iter().all(|n| n != name.trim()) {
        names.insert(0, name.trim().replace(['\r', '\n'], " "));
        names.truncate(KEPT);
        _ = std::fs::create_dir_all(data_dir()).and_then(|()| std::fs::write(file(), names.join("\n")));
    }
}

/// Identifiant, blocage et date de la dernière notification de chaque application connue de Windows.
unsafe fn senders() -> Vec<(String, bool, i64)> {
    let mut all = Vec::new();
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, SEEN, None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return all;
        }
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            if RegEnumKeyExW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            let id = HSTRING::from_wide(&name[..len as usize]);
            let (mut on, mut last) = (1u32, 0i64);
            _ = RegGetValueW(key, &id, w!("Enabled"), RRF_RT_REG_DWORD, None, Some(&mut on as *mut _ as _), Some(&mut 4));
            _ = RegGetValueW(key, &id, w!("LastNotificationAddedTime"), RRF_RT_REG_QWORD, None, Some(&mut last as *mut _ as _), Some(&mut 8));
            if last > 0 {
                all.push((id.to_string_lossy(), on == 0, last));
            }
        }
        _ = RegCloseKey(key);
    }
    all
}

unsafe fn menu(id: &str) -> Option<(String, Logo)> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{id}")), None).ok()?;
        let raw = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let name = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as _));
        let name = name.filter(|n| !n.is_empty())?.replace(['\r', '\n', '\t'], " ");
        let logo = match Logo::of(&name) {
            Logo::Unknown => icon(&item).map_or(Logo::Unknown, |i| Logo::Icon(Arc::new(i))),
            known => known,
        };
        Some((name, logo))
    }
}

/// L'icône de l'application, ramenée à 15 x 15 points de lumière.
unsafe fn icon(item: &IShellItem) -> Option<[u8; 225]> {
    const SIDE: usize = 60;
    unsafe {
        let bitmap = item.cast::<IShellItemImageFactory>().ok()?.GetImage(SIZE { cx: SIDE as i32, cy: SIDE as i32 }, SIIGBF_ICONONLY).ok()?;
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: SIDE as i32, biHeight: -(SIDE as i32), biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u32; SIDE * SIDE];
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(dc, bitmap, 0, SIDE as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        _ = DeleteDC(dc);
        _ = DeleteObject(bitmap.into());
        (lines == SIDE as i32).then(|| lights(&px, SIDE))
    }
}

/// Moyenne de la lumière par point, étirée pour que le plus clair soit blanc. Une icône presque noire garde sa silhouette.
fn lights(px: &[u32], side: usize) -> [u8; 225] {
    let cell = side / 15;
    let mean = |i: usize, value: &dyn Fn(u32) -> u32| {
        let (left, top) = (i % 15 * cell, i / 15 * cell);
        (0..cell * cell).map(|j| value(px[(top + j / cell) * side + left + j % cell])).sum::<u32>() / (cell * cell) as u32
    };
    let light = |p: u32| ((p >> 16 & 255) * 54 + (p >> 8 & 255) * 183 + (p & 255) * 19) / 256;
    let lit: [u32; 225] = std::array::from_fn(|i| mean(i, &light));
    let top = lit.iter().copied().max().unwrap_or(0);
    if top < 64 {
        return std::array::from_fn(|i| mean(i, &|p| p >> 24) as u8);
    }
    lit.map(|l| (l * 255 / top) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icones() {
        // Une icône à moitié grise : le gris devient blanc, le vide reste noir.
        let half: Vec<u32> = (0..900).map(|i| if i % 30 < 15 { 0xff808080 } else { 0 }).collect();
        let l = lights(&half, 30);
        assert_eq!((l[0], l[14]), (255, 0));
        // Une icône noire : sa silhouette.
        let black: Vec<u32> = (0..900).map(|i| if i < 450 { 0xff000000 } else { 0 }).collect();
        let l = lights(&black, 30);
        assert_eq!((l[0], l[224]), (255, 0));
        assert_eq!(lights(&[0; 900], 30), [0; 225]);
    }

    #[test]
    fn entre_processus() {
        let icon = Logo::Icon(Arc::new(std::array::from_fn(|i| i as u8)));
        for (name, logo, blocked) in [("Machin, Truc & Cie", icon, false), ("Discord", Logo::Known(0), true), ("Chose", Logo::Unknown, false)] {
            let one = ("a.b!c".to_owned(), App { name: name.into(), logo, blocked });
            assert_eq!(decode(encode(&one).trim_end()), Some(one));
        }
        assert_eq!(decode("running 0 tests"), None);
    }

    /// Les applications de ce PC, noms seulement : `cargo test -- --ignored --nocapture ce_pc`.
    #[test]
    #[ignore]
    fn ce_pc() {
        unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
        let start = std::time::Instant::now();
        let list = scan();
        println!("{} applications en {:?}", list.len(), start.elapsed());
        let mut c = crate::draw::Canvas::card(310, 24 * list.len().max(1) as i32 + 16);
        for (i, (_, app)) in list.iter().enumerate() {
            println!("{}{}", app.name, if app.blocked { " (coupée dans Windows)" } else { "" });
            c.logo(&app.logo, 16, 12 + 24 * i as i32, crate::draw::ON);
            c.text(&app.name, 42.0, 24.0 + 24.0 * i as f32, 13.0, crate::draw::Weight::Regular, crate::draw::ON, 0.0, 240.0);
        }
        crate::cards::tests::save("applications", &c);
    }
}
