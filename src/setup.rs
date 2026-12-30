//! Installation et retrait : `Luciole.exe` est son propre installateur, pour cet utilisateur et sans droits d'administrateur.
//! Lancé d'ailleurs que de son dossier, il s'y copie, s'inscrit dans Windows et démarre la copie. Une mise à jour fait la même chose.

use std::io::{Error, Result};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, PCWSTR, w};

use crate::lang::{t, tf};
use crate::update::{SITE, VERSION, newer};
use crate::{HUB, data_dir};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Là où le Gestionnaire des tâches note qu'un programme de démarrage a été désactivé : premier octet impair.
const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
/// Fiche affichée dans « Applications installées ».
const CARD: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Luciole");
const NAME: PCWSTR = w!("Luciole");

/// L'emplacement installé.
pub fn exe() -> PathBuf {
    data_dir().with_file_name("Programs").join("Luciole\\Luciole.exe")
}

/// Vrai si ce programme est la copie installée.
pub fn at_home() -> bool {
    let real = |p: PathBuf| std::fs::canonicalize(p).ok();
    let here = std::env::current_exe().ok().and_then(real);
    here.is_some() && here == real(exe())
}

fn shortcut() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Microsoft\\Windows\\Start Menu\\Programs\\Luciole.lnk"))
}

fn message(text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe { MessageBoxW(None, &HSTRING::from(text), NAME, style | MB_SETFOREGROUND) }
}

/// Installe cette version et la démarre. `quiet` : sans ouvrir de fenêtre ensuite.
pub fn install(quiet: bool) {
    if let Err(e) = try_install(quiet) {
        message(&tf!("Luciole n’a pas pu s’installer.\n\n{e}", "Luciole could not be installed.\n\n{e}"), MB_ICONERROR);
    }
}

fn try_install(quiet: bool) -> Result<()> {
    if !data_dir().is_absolute() {
        return Err(Error::other(t("Le dossier de l’utilisateur est introuvable.", "The user folder could not be found.")));
    }
    let (target, installed) = (exe(), text(CARD, w!("DisplayVersion")));
    let folder = target.parent().unwrap_or(Path::new("."));
    // Un vieux fichier retrouvé dans les téléchargements ne remplace pas une version plus récente.
    if !target.is_file() || !installed.as_ref().is_some_and(|v| newer(v, VERSION)) {
        stop_running();
        std::fs::create_dir_all(folder)?;
        // Lu puis réécrit, et non copié : la copie garderait la marque « venu d'Internet », et Windows poserait la question à chaque démarrage.
        let fresh = target.with_extension("nouveau");
        std::fs::write(&fresh, std::fs::read(std::env::current_exe()?)?)?;
        replace(&fresh, &target)?;
        register(&target);
        if installed.is_none() {
            set_startup(true);
        }
    }
    let mut command = Command::new(&target);
    if !quiet {
        command.arg("--parametres");
    }
    let child = command.current_dir(folder).spawn()?;
    unsafe { _ = AllowSetForegroundWindow(child.id()) };
    Ok(())
}

/// L'ancien programme peut rester verrouillé un instant, par exemple par l'antivirus.
fn replace(from: &Path, to: &Path) -> Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(from, to) {
            Err(_) if tries < 15 => std::thread::sleep(Duration::from_millis(200)),
            done => return done,
        }
        tries += 1;
    }
}

/// Ferme la Luciole en cours, en douceur d'abord pour qu'elle retire son icône.
fn stop_running() {
    unsafe {
        let Ok(hub) = FindWindowW(HUB, None) else { return };
        let mut pid = 0;
        GetWindowThreadProcessId(hub, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid) else { return };
        _ = PostMessageW(Some(hub), WM_CLOSE, WPARAM(0), LPARAM(0));
        if WaitForSingleObject(process, 5000) != WAIT_OBJECT_0 {
            _ = TerminateProcess(process, 0);
            WaitForSingleObject(process, 2000);
        }
        _ = CloseHandle(process);
    }
}

fn register(exe: &Path) {
    let (quoted, folder) = (format!("\"{}\"", exe.display()), exe.parent().unwrap_or(exe).display().to_string());
    for (name, value) in [
        (w!("DisplayName"), "Luciole".to_owned()),
        (w!("DisplayVersion"), VERSION.into()),
        (w!("Publisher"), "h-campos".into()),
        (w!("DisplayIcon"), exe.display().to_string()),
        (w!("InstallLocation"), folder),
        (w!("URLInfoAbout"), SITE.into()),
        (w!("UninstallString"), format!("{quoted} --desinstaller")),
        (w!("QuietUninstallString"), format!("{quoted} --desinstaller --silencieux")),
    ] {
        set_text(CARD, name, &value);
    }
    let size = std::fs::metadata(exe).map_or(0, |m| m.len() / 1024) as u32;
    for (name, value) in [(w!("NoModify"), 1), (w!("NoRepair"), 1), (w!("EstimatedSize"), size)] {
        unsafe { _ = RegSetKeyValueW(HKEY_CURRENT_USER, CARD, name, REG_DWORD.0, Some(&value as *const u32 as _), 4) };
    }
    _ = make_shortcut(exe);
}

/// Dans le menu Démarrer, pour la rouvrir après l'avoir quittée.
fn make_shortcut(exe: &Path) -> windows::core::Result<()> {
    let Some(path) = shortcut() else { return Ok(()) };
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(path.as_path()), true)
    }
}

pub fn uninstall(quiet: bool) {
    if !data_dir().is_absolute() || !quiet && message(t("Désinstaller Luciole ?\n\nTes paramètres, tes tâches, tes liens d’agenda et tes clés seront aussi effacés de ce PC.", "Uninstall Luciole?\n\nYour settings, to-do list, calendar links and keys will also be erased from this PC."), MB_YESNO | MB_ICONQUESTION) != IDYES {
        return;
    }
    stop_running();
    set_startup(false);
    unsafe {
        _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, NAME);
        _ = RegDeleteTreeW(HKEY_CURRENT_USER, CARD);
    }
    _ = shortcut().map(std::fs::remove_file);
    _ = std::fs::remove_dir_all(data_dir());
    // Un programme ne peut pas s'effacer lui-même : une commande invisible s'en charge juste après sa fin.
    let shell = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32\\cmd.exe");
    const HIDDEN: u32 = 0x0800_0000; // CREATE_NO_WINDOW
    _ = Command::new(shell).raw_arg("/c ping -n 3 127.0.0.1 >nul & rmdir /s /q \"%LOCALAPPDATA%\\Programs\\Luciole\"").current_dir(std::env::temp_dir()).creation_flags(HIDDEN).spawn();
}

pub fn startup() -> bool {
    let mut state = [0u8; 12];
    let mut size = state.len() as u32;
    unsafe { _ = RegGetValueW(HKEY_CURRENT_USER, APPROVED, NAME, RRF_RT_REG_BINARY, None, Some(state.as_mut_ptr() as _), Some(&mut size)) };
    text(RUN, NAME).is_some() && state[0] & 1 == 0
}

pub fn set_startup(on: bool) {
    unsafe {
        if on {
            set_text(RUN, NAME, &format!("\"{}\"", exe().display()));
            _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, NAME);
        } else {
            _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME);
        }
    }
}

fn text(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut value = [0u16; 512];
    let mut size = size_of_val(&value) as u32;
    let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, None, Some(value.as_mut_ptr() as _), Some(&mut size)) };
    (status == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&value[..(size as usize / 2).saturating_sub(1)]))
}

fn set_text(key: PCWSTR, name: PCWSTR, value: &str) {
    let value = HSTRING::from(value);
    unsafe { _ = RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(value.as_ptr() as _), (value.len() as u32 + 1) * 2) };
}
