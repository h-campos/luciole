//! Luciole, widgets de bureau : une petite fenêtre par carte, posée au-dessus du fond d'écran et sous les autres fenêtres.
//! Rien ne tourne en continu : on redessine au changement de minute, ou quand une source signale du nouveau.
#![windows_subsystem = "windows"]

mod agenda;
mod apps;
mod cards;
mod draw;
mod feeds;
mod http;
mod lang;
mod layout;
mod machine;
mod media;
mod origin;
mod panel;
mod pomodoro;
mod settings;
mod setup;
mod shared;
mod tasks;
mod update;
mod usage;
mod year;
#[cfg(test)]
#[path = "../outils/film.rs"]
mod film;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::Sender;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, CloseClipboard, GetClipboardData, OpenClipboard, RemoveClipboardFormatListener};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

use cards::{Agenda, GitHub, Group, Hit, Moment, Track, Weather};
use draw::Canvas;
use feeds::Ask;
use lang::{Lang, t, tf};
use machine::{Battery, Load};
use media::Event;
use panel::{Action, Facts, GENERAL, LAYOUT, Move, Panel, Search, Version, Zone};
use pomodoro::Pomodoro;
use settings::{City, Settings};
use tasks::Tasks;
use usage::{Failure, States};

const MARGIN: i32 = 14;
const MUSIC: usize = 0;
const CLOCK: usize = 1;
const WEATHER: usize = 2;
const AGENDA: usize = 3;
const NOTIFICATIONS: usize = 4;
const GITHUB: usize = 5;
const AI: usize = 6;
/// À partir d'ici, les modules sont éteints tant qu'on ne les choisit pas.
const EXTRA: usize = 7;
const POMODORO: usize = 7;
const TODO: usize = 8;
const YEAR: usize = 9;
const PC: usize = 10;
const BATTERIES: usize = 11;
const COUNT: usize = 12;
/// D'une case à la suivante : une carte fait 148 de haut, et 148 ou 310 de large.
const STEP: i32 = 148 + MARGIN;
/// Une musique en pause reste affichée cinq minutes, le temps de pouvoir la relancer.
const LINGER: i64 = 5 * 60_000;

const TICK_MINUTE: usize = 1;
const TICK_SECOND: usize = 2;
const TICK_WATCH: usize = 3;
/// Pause dans la frappe avant de chercher une ville.
const TICK_SEARCH: usize = 4;
/// Clignotement du curseur dans un champ.
const TICK_CARET: usize = 5;
/// Prochain point du Pomodoro.
const TICK_POMODORO: usize = 6;
/// Relevé du processeur et de la mémoire.
const TICK_LOAD: usize = 7;
/// Un appareil vient d'être branché ou retiré : on attend que Windows ait fini.
const TICK_DEVICES: usize = 8;
const WM_NEWS: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
/// Relancer Luciole alors qu'elle tourne ouvre ses paramètres.
const WM_OPEN: u32 = WM_APP + 3;
const WM_MOUSEHOVER: u32 = 0x02a1;
const WM_MOUSELEAVE: u32 = 0x02a3;
const CLASS: PCWSTR = w!("Luciole-carte");
const HUB: PCWSTR = w!("Luciole-hub");
const PANEL: PCWSTR = w!("Luciole-parametres");
/// Le détail qui apparaît au passage de la souris.
const TIP: PCWSTR = w!("Luciole-details");

/// Ce que les fils de fond envoient à l'affichage.
enum News {
    Track(Option<Track>),
    Weather(Weather),
    GitHub(GitHub),
    Agenda(Agenda),
    Notifications(Vec<Group>),
    /// Applications à proposer dans les paramètres.
    Apps(Vec<apps::App>),
    /// Réponse d'une IA, par son rang dans `usage::SOURCES`.
    Usage(usize, usage::Answer),
    Batteries(Vec<Battery>),
    /// Le relevé de cette carte n'a pas abouti.
    Failed(usize),
    /// Villes trouvées pour ce texte.
    Cities(String, Option<Vec<City>>),
    /// Version plus récente publiée, s'il y en a une.
    Update(Option<update::Update>),
    /// La mise à jour n'a pas pu s'installer.
    Broken(&'static str),
}

/// La fenêtre des paramètres, tant qu'elle est ouverte.
struct Open {
    window: HWND,
    state: Panel,
    zones: Vec<Zone>,
    /// Les cartes déjà dessinées, tant que la présentation les montre toutes.
    wall: Vec<Canvas>,
    apps: Option<Vec<apps::App>>,
}

struct App {
    hub: HWND,
    cards: [HWND; COUNT],
    media: Sender<Event>,
    feeds: Sender<Ask>,
    track: Option<Track>,
    /// Fond de la carte musique ; `None` quand elle est cachée.
    music: Option<Canvas>,
    /// Dernier instant (ms) où un morceau jouait.
    played: i64,
    dragging: bool,
    weather: Option<Weather>,
    github: Option<GitHub>,
    agenda: Agenda,
    groups: Vec<Group>,
    ais: States,
    /// Limites déjà revenues à zéro sur la carte affichée.
    expired: usize,
    /// Le détail de la carte IA, tant que la souris reste dessus.
    tip: Option<HWND>,
    /// Windows préviendra quand la souris s'arrête sur la carte IA ou la quitte.
    tracked: bool,
    /// Journal de la base des notifications de Windows, et son dernier état connu.
    journal: PathBuf,
    journal_state: Option<(u64, SystemTime)>,
    /// L'icône près de l'horloge est en place.
    tray: bool,
    pomodoro: Pomodoro,
    /// La dernière bulle annonçait la fin d'une séance ou d'une pause.
    called: bool,
    tasks: Tasks,
    load: Load,
    batteries: Vec<Battery>,
    /// Le jour affiché.
    today: i64,
    settings: Settings,
    failed: [bool; COUNT],
    panel: Option<Open>,
    update: Option<update::Update>,
    version: Version,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });
static INBOX: Mutex<Vec<News>> = Mutex::new(Vec::new());

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let asked = |name: &str| args.iter().any(|a| a == name);
    unsafe {
        if asked(apps::ASK) {
            apps::print();
            return Ok(());
        }
        _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let saved = Settings::load();
        saved.as_ref().and_then(|s| s.lang).unwrap_or_else(Lang::system).set();
        if asked("--desinstaller") {
            setup::uninstall(asked("--silencieux"));
            return Ok(());
        }
        // `--ici` : l'essayer sans l'installer.
        if !setup::at_home() && !asked("--ici") {
            setup::install(asked("--silencieux"));
            return Ok(());
        }
        if let Ok(hub) = FindWindowW(HUB, None) {
            let mut pid = 0;
            GetWindowThreadProcessId(hub, Some(&mut pid));
            _ = AllowSetForegroundWindow(pid);
            return PostMessageW(Some(hub), WM_OPEN, WPARAM(0), LPARAM(0));
        }
        be_quiet();

        let instance = GetModuleHandleW(None)?;
        let icon = LoadIconW(Some(instance.into()), PCWSTR(1 as _)).unwrap_or_default();
        for (name, proc) in [(HUB, hub_proc as unsafe extern "system" fn(_, _, _, _) -> _), (CLASS, card_proc), (PANEL, panel_proc), (TIP, tip_proc)] {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: name, hCursor: LoadCursorW(None, IDC_ARROW)?, hIcon: icon, ..Default::default() });
        }
        // Fenêtre invisible qui reçoit minuteurs et annonces système ; elle survit à un redémarrage de l'Explorateur.
        let hub = CreateWindowExW(WS_EX_TOOLWINDOW, HUB, HUB, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance.into()), None)?;
        let target = hub.0 as isize;
        // Premier lancement : pas de carte qui dépend d'un outil absent de ce PC.
        let settings = saved.unwrap_or_else(|| {
            let mut s = Settings::default();
            s.hidden[GITHUB] = feeds::tool("gh").is_none();
            s
        });
        let welcomed = settings.welcomed;
        let mut app = App {
            hub,
            cards: create_cards()?,
            media: media::start(move |track| publish(target, News::Track(track))),
            feeds: feeds::start(settings.clone(), move |news| publish(target, news)),
            track: None,
            music: None,
            played: 0,
            dragging: false,
            weather: None,
            github: None,
            agenda: if feeds::saved_links().is_empty() { Agenda::Missing } else { Agenda::Waiting },
            groups: Vec::new(),
            ais: usage::load(),
            expired: 0,
            tip: None,
            tracked: false,
            journal: feeds::journal(),
            journal_state: None,
            tray: show_tray(hub),
            pomodoro: Pomodoro::load(),
            called: false,
            tasks: Tasks::load(local_minutes() / 1440),
            load: Load::default(),
            batteries: Vec::new(),
            today: local_minutes() / 1440,
            settings,
            failed: [false; COUNT],
            panel: None,
            update: None,
            version: Version::Unknown,
        };
        app.show_all();
        app.watch_or_rest();
        if !welcomed || asked("--parametres") {
            app.open_panel(GENERAL);
        }
        APP.set(Some(app));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        _ = Shell_NotifyIconW(NIM_DELETE, &tray_icon(hub));
    }
    Ok(())
}

/// Dépose une nouvelle pour le fil d'affichage, depuis n'importe quel autre fil.
fn publish(hub: isize, news: News) {
    INBOX.lock().unwrap().push(news);
    unsafe { _ = PostMessageW(Some(HWND(hub as _)), WM_NEWS, WPARAM(0), LPARAM(0)) };
}

fn tray_icon(hub: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hub, uID: 1, ..Default::default() }
}

/// Pose l'icône près de l'horloge. Faux si la barre des tâches n'est pas encore prête : on réessaie à la minute suivante.
fn show_tray(hub: HWND) -> bool {
    unsafe {
        let mut icon = tray_icon(hub);
        icon.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        icon.uCallbackMessage = WM_TRAY;
        icon.szTip[..7].copy_from_slice(w!("Luciole").as_wide());
        icon.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let size = GetSystemMetrics(SM_CXSMICON);
        if let Ok(image) = GetModuleHandleW(None).and_then(|exe| LoadImageW(Some(exe.into()), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_SHARED)) {
            icon.hIcon = HICON(image.0);
        }
        // Windows répond parfois « échec » pour une icône pourtant posée : la modification le confirme.
        (Shell_NotifyIconW(NIM_ADD, &icon).as_bool() || Shell_NotifyIconW(NIM_MODIFY, &icon).as_bool()) && Shell_NotifyIconW(NIM_SETVERSION, &icon).as_bool()
    }
}

/// Bulle de Windows près de l'horloge, avec ou sans son. L'application décide de ce que fait un clic dessus.
fn announce(hub: HWND, title: &str, text: &str, sound: bool) {
    let mut icon = tray_icon(hub);
    icon.uFlags = NIF_INFO;
    icon.dwInfoFlags = NIIF_USER | NIIF_RESPECT_QUIET_TIME | if sound { NIIF_NONE } else { NIIF_NOSOUND };
    let put = |to: &mut [u16], text: &str| to.iter_mut().zip(text.encode_utf16()).for_each(|(to, c)| *to = c);
    put(&mut icon.szInfoTitle, title);
    put(&mut icon.szInfo, text);
    unsafe { _ = Shell_NotifyIconW(NIM_MODIFY, &icon) };
}

/// Le menu de Luciole, le même sur les cartes et sur l'icône près de l'horloge.
fn show_menu(owner: HWND, at: POINT, align: TRACK_POPUP_MENU_FLAGS) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let (mut version, mut skip) = (None, None);
        with_app(|a| {
            version = a.update.as_ref().map(|u| u.version.clone());
            skip = (owner == a.cards[POMODORO]).then(|| (a.pomodoro.next_name(), a.pomodoro.started()));
        });
        if let Some((next, started)) = skip {
            _ = AppendMenuW(menu, MF_STRING, 5, &HSTRING::from(next));
            _ = AppendMenuW(menu, if started { MF_STRING } else { MF_STRING | MF_GRAYED }, 6, &HSTRING::from(t("Tout recommencer", "Start over")));
            _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        }
        if let Some(version) = version {
            _ = AppendMenuW(menu, MF_STRING, 4, &HSTRING::from(tf!("Installer la version {version}", "Install version {version}")));
        }
        _ = AppendMenuW(menu, MF_STRING, 3, &HSTRING::from(t("Paramètres", "Settings")));
        _ = AppendMenuW(menu, MF_STRING, 1, &HSTRING::from(t("Quitter Luciole", "Quit Luciole")));
        _ = SetForegroundWindow(owner); // sans quoi le menu ne se ferme pas au clic ailleurs
        match TrackPopupMenu(menu, TPM_RETURNCMD | align, at.x, at.y, None, owner, None).0 {
            1 => PostQuitMessage(0),
            3 => with_app(|a| a.open_panel(WEATHER)),
            4 => with_app(|a| {
                a.open_panel(GENERAL);
                a.install_update();
            }),
            5 => with_app(|a| a.focus(|p, plan, now| p.skip(plan, now))),
            6 => with_app(|a| a.focus(|p, _, _| p.reset())),
            _ => {}
        }
        _ = DestroyMenu(menu);
    }
}

/// Demande à Windows de traiter ce processus comme du travail de fond : cœurs économes et mémoire non prioritaire.
unsafe fn be_quiet() {
    unsafe {
        let eco = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED, StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED };
        _ = SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, &eco as *const _ as _, size_of_val(&eco) as u32);
        let memory = MEMORY_PRIORITY_INFORMATION { MemoryPriority: MEMORY_PRIORITY_LOW };
        _ = SetProcessInformation(GetCurrentProcess(), ProcessMemoryPriority, &memory as *const _ as _, size_of_val(&memory) as u32);
    }
}

/// Le seul endroit où l'application écrit : paramètres, liens d'agenda, clés chiffrées et derniers relevés des IA.
fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Luciole")
}

fn create_cards() -> Result<[HWND; COUNT]> {
    unsafe {
        // Appartenir au bureau garde les cartes juste au-dessus de lui, y compris après « Afficher le bureau ».
        let desktop = FindWindowW(w!("Progman"), None).ok();
        let instance = GetModuleHandleW(None)?;
        let mut cards = [HWND::default(); COUNT];
        for card in &mut cards {
            let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            *card = CreateWindowExW(style, CLASS, CLASS, WS_POPUP, 0, 0, 148, 148, desktop, None, Some(instance.into()), None)?;
        }
        Ok(cards)
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Minutes locales écoulées depuis 1970, l'unité de `agenda`.
fn local_minutes() -> i64 {
    let t = unsafe { GetLocalTime() };
    agenda::days(t.wYear.into(), t.wMonth.into(), t.wDay.into()) * 1440 + i64::from(t.wHour) * 60 + i64::from(t.wMinute)
}

/// Ouvre une adresse ou une application, hors du fil d'affichage : Windows peut prendre son temps.
fn open(target: impl Into<String>) {
    let target = target.into();
    std::thread::spawn(move || unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let target = HSTRING::from(target);
        // NOASYNC : le fil s'arrête juste après, Windows doit donc avoir fini avant de rendre la main.
        let mut info = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI, lpFile: PCWSTR(target.as_ptr()), nShow: SW_SHOWNORMAL.0, ..Default::default() };
        _ = ShellExecuteExW(&mut info);
    });
}

fn clipboard(owner: HWND) -> Option<String> {
    unsafe {
        // Le programme qui vient de copier peut le tenir encore un instant.
        if !(0..6).any(|n| {
            std::thread::sleep(std::time::Duration::from_millis(n * 8));
            OpenClipboard(Some(owner)).is_ok()
        }) {
            return None;
        }
        let text = GetClipboardData(CF_UNICODETEXT.0 as u32).ok().and_then(|h| {
            let memory = HGLOBAL(h.0);
            let at = GlobalLock(memory) as *const u16;
            let text = (!at.is_null()).then(|| PCWSTR(at).to_string().ok()).flatten();
            _ = GlobalUnlock(memory);
            text
        });
        _ = CloseClipboard();
        text
    }
}

/// Lien d'agenda présent dans le presse-papiers, s'il n'est pas déjà enregistré.
fn copied_link(owner: HWND) -> Option<(&'static str, String)> {
    feeds::calendar_link(&clipboard(owner)?).filter(|link| !feeds::saved_links().contains(link))
}

/// Taille d'affichage de l'écran principal, en pour cent.
fn screen_scale() -> u32 {
    let (mut x, mut y) = (96, 96);
    unsafe { _ = GetDpiForMonitor(MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY), MDT_EFFECTIVE_DPI, &mut x, &mut y) };
    x * 100 / 96
}

/// L'écran principal sans la barre des tâches.
fn work_area() -> RECT {
    let mut area = RECT::default();
    unsafe { _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut area as *mut _ as _), Default::default()) };
    area
}

/// Ses dimensions, ramenées à un affichage à 100 %.
fn screen() -> (f32, f32) {
    let (area, k) = (work_area(), draw::scale());
    ((area.right - area.left) as f32 / k, (area.bottom - area.top) as f32 / k)
}

/// Position de la souris dans une fenêtre, ramenée aux dimensions du dessin.
fn mouse(lp: LPARAM) -> (i32, i32) {
    let real = |v: i16| (v as f32 / draw::scale()).floor() as i32;
    (real(lp.0 as i16), real((lp.0 >> 16) as i16))
}

/// Remet une image à Windows, qui la conserve : aucun tampon ne reste de notre côté.
fn present(window: HWND, image: &Canvas) {
    unsafe {
        let size = SIZE { cx: image.pw, cy: image.ph };
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: image.pw, biHeight: -image.ph, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) else { return };
        std::ptr::copy_nonoverlapping(image.px.as_ptr(), bits as *mut u32, image.px.len());
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, bitmap.into());
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        _ = UpdateLayeredWindow(window, None, None, Some(&size), Some(dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
        SelectObject(dc, old);
        _ = DeleteDC(dc);
        _ = DeleteObject(bitmap.into());
    }
}

impl App {
    fn show_all(&mut self) {
        let scaled = draw::set_scale(screen_scale());
        if self.music.as_ref().is_some_and(|m| scaled || (m.w > 148) != self.wide(MUSIC)) {
            self.music = self.track.as_ref().map(|t| cards::music_base(t, self.wide(MUSIC)));
        }
        if let Some(p) = self.panel.as_mut().filter(|p| scaled || p.state.page == LAYOUT) {
            p.wall.clear();
        }
        self.tick_minute();
        self.tick_second();
        self.tick_pomodoro();
        self.today = local_minutes() / 1440;
        self.expired = usage::expired(&self.ais, local_minutes());
        (0..COUNT).for_each(|card| self.show(card));
        self.arrange();
        self.draw_panel();
    }

    fn visible(&self, card: usize) -> bool {
        !self.settings.hidden[card]
            && match card {
                MUSIC => self.music.is_some(),
                NOTIFICATIONS => !self.groups.is_empty(),
                AGENDA => !matches!(self.agenda, Agenda::Missing),
                AI => !self.shown_ais().is_empty(),
                BATTERIES => !self.batteries.is_empty(),
                _ => true,
            }
    }

    /// Les IA de la carte.
    fn shown_ais(&self) -> Vec<(usize, &usage::State)> {
        usage::shown(&self.ais, &self.settings.asleep)
    }

    fn wide(&self, card: usize) -> bool {
        self.settings.layout.places[card].wide
    }

    /// Dessin d'une carte à cet instant. Celles qui se cachent faute de contenu ont aussi un dessin, pour les paramètres.
    fn image(&self, card: usize, wide: bool) -> Canvas {
        match card {
            MUSIC => match (&self.music, &self.track) {
                (Some(base), Some(t)) if (base.w > 148) == wide => cards::music(base, t, now_ms()),
                (Some(_), Some(t)) => cards::music(&cards::music_base(t, wide), t, now_ms()),
                _ => {
                    let nothing = Track { title: t("Rien en lecture", "Nothing playing").into(), artist: "Spotify".into(), ..Default::default() };
                    cards::music(&cards::music_base(&nothing, wide), &nothing, 0)
                }
            },
            CLOCK => {
                let t = unsafe { GetLocalTime() };
                cards::clock(&Moment { year: t.wYear, hour: t.wHour, minute: t.wMinute, weekday: t.wDayOfWeek, day: t.wDay, month: t.wMonth }, wide)
            }
            WEATHER => cards::weather(self.weather.as_ref(), self.settings.city.is_some(), wide),
            AGENDA => cards::agenda(&self.agenda, local_minutes(), wide),
            NOTIFICATIONS => cards::notifications(&self.groups, wide),
            GITHUB => cards::github(self.github.as_ref(), wide),
            AI => cards::ai(&self.shown_ais(), local_minutes(), wide),
            POMODORO => self.pomodoro.draw(&self.settings.plan, now_ms(), local_minutes(), wide),
            TODO => self.tasks.draw(wide),
            YEAR => year::draw(self.today, self.settings.target.as_ref(), wide),
            PC => self.load.draw(wide),
            _ => machine::draw(&self.batteries, wide),
        }
    }

    /// La carte telle qu'elle sera sur le bureau : la vraie si elle a déjà ses informations, sinon un exemple.
    fn preview(&self, card: usize, wide: bool) -> Canvas {
        let real = match card {
            MUSIC => self.music.is_some(),
            WEATHER => self.weather.is_some(),
            AGENDA => matches!(self.agenda, Agenda::Ready(..)),
            NOTIFICATIONS => !self.groups.is_empty(),
            GITHUB => self.github.is_some(),
            AI => self.shown_ais().iter().any(|(_, s)| s.usage.is_some()),
            POMODORO => self.pomodoro.started() || self.panel.as_ref().is_some_and(|p| p.state.page == LAYOUT),
            TODO => !self.tasks.0.is_empty(),
            PC => self.load.ready(),
            BATTERIES => !self.batteries.is_empty(),
            _ => true,
        };
        if real { self.image(card, wide) } else { cards::example(card, local_minutes(), wide) }
    }

    /// La même, telle que la fenêtre la montre : à sa taille d'origine dans la présentation, en réduction dans la disposition.
    fn tile(&self, card: usize) -> Canvas {
        match &self.panel {
            Some(p) if p.state.page == LAYOUT => self.preview(card, self.wide(card)).shrink(panel::reduction(screen())),
            _ => self.preview(card, layout::Layout::default().places[card].wide),
        }
    }

    /// Redessine une carte, et la fenêtre des paramètres si elle en montre l'aperçu.
    fn show(&self, card: usize) {
        if self.visible(card) {
            present(self.cards[card], &self.image(card, self.wide(card)));
        }
        if card == AI {
            self.draw_tip();
        }
    }

    fn update(&mut self, card: usize) {
        self.show(card);
        let Some(p) = &self.panel else { return };
        if p.wall.len() > card {
            let image = self.tile(card);
            if let Some(p) = &mut self.panel {
                p.wall[card] = image;
            }
            self.draw_panel();
        } else if p.state.page == card {
            self.draw_panel();
        }
    }

    /// Met chaque carte à sa place, sans trou pour celles qui sont cachées, tout en bas de la pile de fenêtres.
    fn arrange(&self) {
        let (area, size, layout) = (work_area(), screen(), &self.settings.layout);
        let real = ((area.right - area.left) as f32, (area.bottom - area.top) as f32);
        let places = layout.arrange(std::array::from_fn(|card| self.visible(card)), layout::grid(size.0, size.1));
        for (window, place) in self.cards.iter().zip(places) {
            let (x, y) = place.map_or((0.0, 0.0), |p| layout.origin(p, real, draw::scale()));
            let flags = SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | if place.is_some() { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
            unsafe { _ = SetWindowPos(*window, Some(HWND_BOTTOM), area.left + x as i32, area.top + y as i32, 0, 0, flags) };
        }
    }

    /// Prochain réveil : au changement de minute.
    fn tick_minute(&self) {
        let t = unsafe { GetLocalTime() };
        let left = 60_000 - (t.wSecond as u32 * 1000 + t.wMilliseconds as u32);
        unsafe { SetCoalescableTimer(Some(self.hub), TICK_MINUTE, left + 15, None, 100) };
    }

    /// Une fenêtre recouvre entièrement cette carte : la redessiner ne servirait à rien. On regarde ses quatre coins et son milieu.
    fn covered(&self, card: usize) -> bool {
        let mut r = RECT::default();
        unsafe { _ = GetWindowRect(self.cards[card], &mut r) };
        let (dx, dy) = ((r.right - r.left) / 8, (r.bottom - r.top) / 8);
        let middle = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        let points = [middle, (r.left + dx, r.top + dy), (r.right - dx, r.top + dy), (r.left + dx, r.bottom - dy), (r.right - dx, r.bottom - dy)];
        points.iter().all(|(x, y)| unsafe { WindowFromPoint(POINT { x: *x, y: *y }) } != self.cards[card])
    }

    /// Redessine une carte qui avance toute seule, si quelqu'un peut la voir.
    fn refresh(&mut self, card: usize) {
        let previewed = self.panel.as_ref().is_some_and(|p| p.state.page == card || !p.wall.is_empty());
        if previewed || !self.covered(card) {
            self.update(card);
        }
    }

    /// Relève le processeur et la mémoire. Le premier relevé n'est qu'un point de départ : le suivant vient vite.
    fn measure(&mut self) {
        let first = !self.load.ready();
        self.load.sample();
        if first {
            unsafe { SetCoalescableTimer(Some(self.hub), TICK_LOAD, if self.load.ready() { 5000 } else { 1000 }, None, 500) };
        }
        if self.load.ready() {
            self.refresh(PC);
        }
    }

    /// Un geste sur le Pomodoro, puis tout ce qui en découle.
    fn focus(&mut self, act: impl FnOnce(&mut Pomodoro, &pomodoro::Plan, i64)) {
        act(&mut self.pomodoro, &self.settings.plan, now_ms());
        self.pomodoro.save();
        self.update(POMODORO);
        self.tick_pomodoro();
    }

    /// Fait avancer le minuteur, annonce la fin d'une séance, et prévoit le prochain réveil : aucun s'il est arrêté.
    fn tick_pomodoro(&mut self) {
        let (plan, now) = (self.settings.plan, now_ms());
        let on = !self.settings.hidden[POMODORO];
        if on && self.pomodoro.advance(&plan, now) {
            self.pomodoro.save();
            self.called = true;
            let (title, text) = self.pomodoro.news(&plan);
            announce(self.hub, title, &text, true);
        }
        unsafe {
            match self.pomodoro.wait(&plan, now).filter(|_| on) {
                Some(wait) => _ = SetCoalescableTimer(Some(self.hub), TICK_POMODORO, wait + 15, None, 100),
                None => _ = KillTimer(Some(self.hub), TICK_POMODORO),
            }
        }
    }

    /// Enregistre la liste et la montre.
    fn set_tasks(&mut self, edit: impl FnOnce(&mut Tasks, i64)) {
        edit(&mut self.tasks, self.today);
        if !self.tasks.save() && let Some(p) = &mut self.panel {
            p.state.note = Some((true, t("Impossible d’enregistrer sur ce PC.", "Could not save on this PC.").into()));
        }
        self.update(TODO);
    }

    /// Règle les réveils sur les cartes allumées : l'arrivée de notifications, et la charge du PC.
    fn watch_or_rest(&mut self) {
        if self.settings.hidden[PC] {
            unsafe { _ = KillTimer(Some(self.hub), TICK_LOAD) };
            self.load = Load::default();
        } else if !self.load.started() {
            self.measure();
        }
        unsafe {
            if self.settings.hidden[NOTIFICATIONS] {
                _ = KillTimer(Some(self.hub), TICK_WATCH);
            } else {
                SetCoalescableTimer(Some(self.hub), TICK_WATCH, 2000, None, 1000);
            }
        }
    }

    /// Changement de minute : l'heure, le compte à rebours de l'agenda et, plus rarement, la remise à zéro d'une IA.
    fn minute(&mut self) {
        self.tick_minute();
        self.update(CLOCK);
        if !self.tray {
            self.tray = show_tray(self.hub);
        }
        if self.track.as_ref().is_some_and(|t| !t.playing) {
            self.update_music();
        }
        if matches!(self.agenda, Agenda::Ready(..)) {
            self.update(AGENDA);
        }
        let expired = usage::expired(&self.ais, local_minutes());
        if expired != self.expired {
            self.expired = expired;
            self.update(AI);
        }
        let today = local_minutes() / 1440;
        if self.tasks.settle(today) {
            self.set_tasks(|_, _| {});
        }
        if today != self.today {
            self.today = today;
            self.update(YEAR);
        }
    }

    /// La souris s'est arrêtée sur la carte IA : si la carte ne dit pas tout, le détail s'ouvre à côté.
    fn show_tip(&mut self) {
        if self.tip.is_some() || !cards::ai_brief(self.shown_ais().len(), self.wide(AI)) {
            return;
        }
        // Au-dessus des autres fenêtres, et transparent pour la souris.
        let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOPMOST;
        self.tip = unsafe { GetModuleHandleW(None).and_then(|exe| CreateWindowExW(style, TIP, TIP, WS_POPUP, 0, 0, 0, 0, None, None, Some(exe.into()), None)).ok() };
        self.draw_tip();
    }

    fn draw_tip(&self) {
        let Some(tip) = self.tip else { return };
        let image = cards::ai_details(&self.shown_ais(), local_minutes());
        present(tip, &image);
        let (area, gap, mut card) = (work_area(), (MARGIN as f32 * draw::scale()) as i32, RECT::default());
        unsafe { _ = GetWindowRect(self.cards[AI], &mut card) };
        // Du côté où il y a la place, à hauteur de la carte.
        let right = card.left + card.right < area.left + area.right;
        let x = if right { card.right + gap } else { card.left - gap - image.pw };
        let y = card.top.min(area.bottom - gap - image.ph).max(area.top);
        let shown = if self.visible(AI) { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
        unsafe { _ = SetWindowPos(tip, Some(HWND_TOPMOST), x.min(area.right - image.pw).max(area.left), y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | shown) };
    }

    fn hide_tip(&mut self) {
        if let Some(tip) = self.tip.take() {
            unsafe { _ = DestroyWindow(tip) };
        }
    }

    /// Relit les batteries dans deux secondes, si leur carte est allumée.
    fn devices(&self) {
        if !self.settings.hidden[BATTERIES] {
            unsafe { SetCoalescableTimer(Some(self.hub), TICK_DEVICES, 2000, None, 1000) };
        }
    }

    /// Windows ne prévient pas de l'arrivée d'une notification : on regarde si son journal a bougé, sans l'ouvrir en lecture.
    fn watch(&mut self) {
        let state = std::fs::metadata(&self.journal).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
        if state != self.journal_state {
            self.journal_state = state;
            _ = self.feeds.send(Ask::Notifications);
        }
    }

    fn receive(&mut self, news: News) {
        let source = match &news {
            News::Weather(_) => Some(WEATHER),
            News::GitHub(_) => Some(GITHUB),
            News::Agenda(_) => Some(AGENDA),
            News::Notifications(_) => Some(NOTIFICATIONS),
            _ => None,
        };
        if let Some(card) = source.filter(|c| self.failed[*c]) {
            self.failed[card] = false;
            self.draw_panel();
        }
        match news {
            News::Failed(card) => {
                match self.failed.get_mut(card) {
                    Some(failed) => *failed = true,
                    None if self.version == Version::Checking => self.version = Version::Broken(t("GitHub ne répond pas", "GitHub is not responding")),
                    None => {}
                }
                self.draw_panel();
            }
            News::Update(_) if matches!(self.version, Version::Loading(_)) => {} // une installation est déjà en route
            News::Update(found) => {
                self.version = found.as_ref().map_or(Version::Current, |u| Version::Ready(u.version.clone()));
                if let Some(u) = found.as_ref().filter(|u| u.version != self.settings.announced) {
                    self.settings.announced = u.version.clone();
                    _ = self.settings.save();
                    self.called = false;
                    announce(self.hub, &tf!("Luciole {} est disponible", "Luciole {} is available", u.version), t("Clique ici pour l’installer.", "Click here to install it."), false);
                }
                self.update = found;
                self.draw_panel();
            }
            News::Broken(why) => {
                self.version = Version::Broken(why);
                self.draw_panel();
            }
            News::Cities(text, found) => {
                if let Some(p) = self.panel.as_mut().filter(|p| p.state.page == WEATHER && matches!(p.state.search, Search::Waiting) && p.state.field.text == text) {
                    p.state.search = found.map_or(Search::Failed, Search::Found);
                    self.draw_panel();
                }
            }
            News::Track(track) => {
                if [&self.track, &track].into_iter().flatten().any(|t| t.playing) {
                    self.played = now_ms();
                }
                self.track = track;
                self.update_music();
            }
            News::Weather(w) => {
                self.weather = Some(w);
                self.update(WEATHER);
            }
            News::GitHub(g) => {
                self.github = Some(g);
                self.update(GITHUB);
            }
            News::Agenda(a) => {
                self.set_agenda(a);
                if let Some(p) = self.panel.as_mut().filter(|p| p.state.page == AGENDA) {
                    p.state.note = None;
                    self.draw_panel();
                }
            }
            News::Usage(source, answer) => self.set_ai(source, answer),
            News::Batteries(list) => {
                if list != self.batteries {
                    let was = self.visible(BATTERIES);
                    self.batteries = list;
                    self.update(BATTERIES);
                    if was != self.visible(BATTERIES) {
                        self.arrange();
                    }
                }
            }
            News::Apps(list) => {
                if let Some(p) = &mut self.panel {
                    p.apps = Some(list);
                    self.draw_panel();
                }
            }
            News::Notifications(groups) => {
                if groups != self.groups {
                    let was = self.visible(NOTIFICATIONS);
                    self.groups = groups;
                    self.update(NOTIFICATIONS);
                    if was != self.visible(NOTIFICATIONS) {
                        self.arrange();
                    }
                }
            }
        }
    }

    /// La carte IA n'est sur le bureau que si une IA est reliée.
    fn set_ai(&mut self, source: usize, answer: usage::Answer) {
        let mut state = self.ais[source].clone();
        state.receive(answer);
        // L'IA dont le guide est ouvert vient de répondre : il a fait son travail.
        let arrived = state.usage.is_some() && self.panel.as_ref().is_some_and(|p| p.state.wait == Some(panel::guide_of(source)));
        if state == self.ais[source] && !arrived {
            return;
        }
        let was = self.visible(AI);
        let read = state.usage != self.ais[source].usage;
        self.ais[source] = state;
        if read {
            usage::save(&self.ais);
        }
        self.expired = usage::expired(&self.ais, local_minutes());
        if let Some(p) = self.panel.as_mut().filter(|_| arrived) {
            p.state.wait = None;
            p.state.note = Some((false, tf!("{} est relié.", "{} is linked.", usage::SOURCES[source].name)));
        }
        self.update(AI);
        self.draw_panel();
        if was != self.visible(AI) {
            self.arrange();
        }
    }

    /// Enregistre la clé copiée et lit cette API tout de suite.
    fn use_key(&mut self, source: usize, key: &str) {
        let saved = usage::save_key(source, Some(key));
        if let Some(p) = &mut self.panel {
            p.state.wait = None;
            p.state.note = Some(if saved { (false, tf!("Clé d’{} enregistrée.", "{} key saved.", usage::SOURCES[source].name)) } else { (true, t("Impossible d’enregistrer la clé sur ce PC.", "The key could not be saved on this PC.").into()) });
        }
        if saved {
            self.ais[source] = Default::default();
            self.change(|s| s.asleep.0[source] = false);
            _ = self.feeds.send(Ask::Ai(Some(source)));
            self.show_all();
        }
    }

    /// Enregistre le lien copié et relit l'agenda.
    fn use_link(&mut self, link: (&'static str, String)) {
        if feeds::save_link(link).is_ok() {
            if matches!(self.agenda, Agenda::Missing) {
                self.set_agenda(Agenda::Waiting);
            }
            _ = self.feeds.send(Ask::Refresh(AGENDA));
        }
    }

    /// La carte Agenda n'est sur le bureau que si un agenda est relié.
    fn set_agenda(&mut self, agenda: Agenda) {
        let was = self.visible(AGENDA);
        self.agenda = agenda;
        self.update(AGENDA);
        if was != self.visible(AGENDA) {
            self.arrange();
        }
    }

    /// Après un changement de morceau, d'état ou de volume : redessine la carte, la montre ou la cache.
    fn update_music(&mut self) {
        let (was, now) = (self.visible(MUSIC), now_ms());
        self.music = self.track.as_ref().filter(|t| t.playing || now - self.played < LINGER).map(|t| cards::music_base(t, self.wide(MUSIC)));
        self.show_music();
        if was != self.visible(MUSIC) {
            self.arrange();
        }
    }

    fn show_music(&mut self) {
        self.update(MUSIC);
        self.tick_second();
    }

    /// La progression n'a besoin d'un réveil par seconde que si elle avance et qu'on la voit.
    fn tick_second(&self) {
        let now = now_ms();
        let wait = self.track.as_ref().filter(|t| self.visible(MUSIC) && t.playing && t.position_at(now) < t.duration).map(|t| 1000 - (t.position_at(now) % 1000) as u32 + 10);
        unsafe {
            match wait {
                Some(wait) => _ = SetCoalescableTimer(Some(self.hub), TICK_SECOND, wait, None, 100),
                None => _ = KillTimer(Some(self.hub), TICK_SECOND),
            }
        }
    }

    fn set_volume(&mut self, level: f32) {
        if let Some(t) = &mut self.track {
            t.volume = Some(level);
            _ = self.media.send(Event::Volume(level));
            self.update_music();
        }
    }

    fn clickable(&self, card: usize, x: i32, y: i32) -> bool {
        match card {
            MUSIC => cards::music_hit(x, y, self.wide(MUSIC)).is_some(),
            NOTIFICATIONS => cards::notification_hit(y).is_some_and(|i| i < self.groups.len()),
            WEATHER => self.settings.city.is_none(),
            AGENDA | GITHUB | AI | POMODORO | PC | BATTERIES => true,
            TODO => tasks::hit(&self.tasks, x, y, self.wide(TODO)).is_some(),
            YEAR => self.settings.target.is_none(),
            _ => false,
        }
    }

    fn click(&mut self, card: usize, x: i32, y: i32) {
        match card {
            MUSIC => {
                if let Some(hit) = cards::music_hit(x, y, self.wide(MUSIC)) {
                    self.click_music(hit);
                }
            }
            WEATHER if self.settings.city.is_none() => self.open_panel(WEATHER),
            // L'agenda du rendez-vous cliqué, ou à défaut le premier relié.
            AGENDA => match &self.agenda {
                Agenda::Ready(_, Some(_)) => self.open_panel(AGENDA),
                state => open(cards::agenda_hit(state, local_minutes(), y, self.wide(AGENDA)).unwrap_or_else(|| feeds::saved_links().first().map_or(agenda::Event::GOOGLE, |(_, link)| feeds::home(link)))),
            },
            NOTIFICATIONS => {
                if let Some(group) = cards::notification_hit(y).and_then(|i| self.groups.get(i)) {
                    open(group.open.as_str());
                    _ = self.feeds.send(Ask::Dismiss(group.ids.clone()));
                }
            }
            GITHUB => open("https://github.com/"),
            POMODORO => {
                let skip = pomodoro::on_skip(x, y, self.wide(POMODORO));
                self.focus(|p, plan, now| if skip { p.skip(plan, now) } else { p.toggle(plan, now) });
            }
            TODO => match tasks::hit(&self.tasks, x, y, self.wide(TODO)) {
                Some(tasks::Hit::Task(i)) => self.set_tasks(|tasks, today| tasks.toggle(i, today)),
                Some(tasks::Hit::Add) => {
                    self.open_panel(TODO);
                    // Prêt à écrire, sauf pendant la présentation.
                    if let Some(p) = self.panel.as_mut().filter(|p| p.state.tour.is_none()) {
                        p.state.focus = Some(Action::Field);
                        self.blink(false, false);
                    }
                }
                None => {}
            },
            YEAR if self.settings.target.is_none() => self.open_panel(YEAR),
            PC => open("taskmgr.exe"),
            BATTERIES => open(if self.batteries.iter().any(|b| !b.name.is_empty()) { "ms-settings:bluetooth" } else { "ms-settings:powersleep" }),
            AI => {
                self.hide_tip();
                // Le détail ne revient pas tant que la souris n'est pas sortie de la carte.
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_CANCEL | TME_HOVER, hwndTrack: self.cards[AI], dwHoverTime: 0 };
                unsafe { _ = TrackMouseEvent(&mut track) };
                match cards::ai_hit(&self.shown_ais(), local_minutes(), x, y, self.wide(AI)) {
                    Some(source) if self.ais[source].failure != Some(Failure::Refused) => open(usage::SOURCES[source].page),
                    _ => self.open_panel(AI),
                }
            }
            _ => {}
        }
    }

    fn click_music(&mut self, hit: Hit) {
        match hit {
            Hit::Toggle => _ = self.media.send(Event::Toggle),
            Hit::Previous => _ = self.media.send(Event::Previous),
            Hit::Next => _ = self.media.send(Event::Next),
            Hit::Volume(v) => {
                self.dragging = self.track.is_some();
                self.set_volume(v);
            }
        }
    }
}

/// La fenêtre des paramètres.
impl App {
    /// Ouvre les paramètres à une page, ou la présentation si elle n'a pas encore été vue.
    fn open_panel(&mut self, page: usize) {
        unsafe {
            if self.panel.is_none() {
                let area = work_area();
                let instance = GetModuleHandleW(None).ok().map(Into::into);
                let Ok(window) = CreateWindowExW(WS_EX_LAYERED | WS_EX_APPWINDOW, PANEL, PANEL, WS_POPUP | WS_SYSMENU, (area.left + area.right) / 2, (area.top + area.bottom) / 2, 0, 0, None, None, instance, None) else { return };
                let state = Panel { startup: setup::startup(), gh: feeds::tool("gh").is_some(), ..Default::default() };
                self.panel = Some(Open { window, state, zones: Vec::new(), wall: Vec::new(), apps: None });
                _ = AddClipboardFormatListener(window);
                _ = self.feeds.send(Ask::Apps);
            }
            if let Some(Open { state, .. }) = &mut self.panel && state.tour.is_none() {
                if self.settings.welcomed {
                    state.enter(page, &self.settings);
                } else {
                    state.step(0, &self.settings);
                }
            }
            self.draw_panel();
            if let Some(p) = &self.panel {
                _ = ShowWindow(p.window, SW_SHOW);
                _ = SetForegroundWindow(p.window);
            }
        }
    }

    fn close_panel(&mut self) {
        if let Some(p) = self.panel.take() {
            unsafe {
                _ = RemoveClipboardFormatListener(p.window);
                _ = DestroyWindow(p.window);
            }
            // Fermée en route, la présentation ne revient pas d'elle-même : elle se retrouve dans la page Général.
            if p.state.tour.is_some() && !self.settings.welcomed {
                self.settings.welcomed = true;
                _ = self.settings.save();
            }
        }
    }

    fn draw_panel(&mut self) {
        let Some(p) = &self.panel else { return };
        let all = panel::walled(p.state.tour) || p.state.page == LAYOUT;
        let wall = match all {
            true if p.wall.is_empty() => Some((0..COUNT).map(|card| self.tile(card)).collect()),
            true => None,
            false => Some(Vec::new()),
        };
        if let (Some(p), Some(wall)) = (&mut self.panel, wall) {
            p.wall = wall;
        }
        let Some(p) = &self.panel else { return };
        let page = p.state.page;
        let links = feeds::saved_links();
        let facts = Facts {
            settings: &self.settings,
            card: (page < COUNT).then(|| self.image(page, self.wide(page))),
            all: &p.wall,
            seen: std::array::from_fn(|card| self.visible(card)),
            screen: screen(),
            agenda: &self.agenda,
            linked: panel::SERVICES.map(|service| links.iter().any(|(s, _)| *s == service)),
            ais: &self.ais,
            login: self.github.as_ref().map(|g| g.login.as_str()),
            failed: self.failed,
            version: &self.version,
            apps: p.apps.as_deref(),
            tasks: &self.tasks,
            batteries: &self.batteries,
            today: self.today,
        };
        let (image, zones) = panel::view(&p.state, &facts);
        let mut old = RECT::default();
        unsafe { _ = GetWindowRect(p.window, &mut old) };
        present(p.window, &image);
        // Toutes les pages n'ont pas la même taille : le centre reste en place, sans sortir de l'écran.
        if (old.right - old.left, old.bottom - old.top) != (image.pw, image.ph) {
            let area = work_area();
            let x = ((old.left + old.right - image.pw) / 2).min(area.right - image.pw).max(area.left);
            let y = ((old.top + old.bottom - image.ph) / 2).min(area.bottom - image.ph).max(area.top);
            unsafe { _ = SetWindowPos(p.window, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
            self.entitle();
        }
        if let Some(p) = &mut self.panel {
            p.zones = zones;
        }
    }

    /// Le titre que Windows montre dans la barre des tâches.
    fn entitle(&self) {
        let Some(p) = &self.panel else { return };
        let title = if p.state.tour.is_some() { t("Bienvenue dans Luciole", "Welcome to Luciole") } else { t("Paramètres de Luciole", "Luciole settings") };
        unsafe { _ = SetWindowTextW(p.window, &HSTRING::from(title)) };
    }

    /// La souris bouge ou se relâche en tenant une carte de la disposition.
    fn drag(&mut self, x: i32, y: i32, end: bool) {
        let Some(p) = self.panel.as_mut().filter(|p| p.state.drag.is_some()) else { return };
        p.state.pull(x, y);
        if end {
            let layout = p.state.dropped(&self.settings, screen());
            p.state.drag = None;
            self.change(|s| s.layout = layout);
        }
        self.draw_panel();
    }

    /// Enregistre un changement, prévient les relevés et remet le bureau en ordre.
    fn change(&mut self, edit: impl FnOnce(&mut Settings)) {
        let old = self.settings.clone();
        edit(&mut self.settings);
        if self.settings == old {
            return;
        }
        if self.settings.save().is_err() && let Some(p) = &mut self.panel {
            p.state.note = Some((true, t("Impossible d’enregistrer sur ce PC.", "Could not save on this PC.").into()));
        }
        if self.settings.city != old.city {
            (self.weather, self.failed[WEATHER]) = (None, false);
        }
        if self.settings.github != old.github {
            (self.github, self.failed[GITHUB]) = (None, false);
        }
        _ = self.feeds.send(Ask::Settings(self.settings.clone()));
        self.watch_or_rest();
        self.show_all();
    }

    fn act(&mut self, action: Action) {
        let Some(shown) = &mut self.panel else { return };
        let (window, p) = (shown.window, &mut shown.state);
        p.focus = Some(action);
        let confirmed = p.confirm.take();
        match action {
            Action::Close => return self.close_panel(),
            Action::Page(page) => {
                p.enter(page, &self.settings);
                self.returned();
            }
            Action::Field => {}
            Action::Show(card) => self.change(|s| s.hidden[card] ^= true),
            Action::App(i) => match shown.apps.as_ref().and_then(|a| a.get(i)) {
                Some(app) if app.blocked => open("ms-settings:notifications"),
                Some(app) => {
                    let name = app.name.clone();
                    self.change(|s| match s.muted.iter().position(|m| *m == name) {
                        Some(at) => _ = s.muted.remove(at),
                        None => s.muted.push(name),
                    });
                }
                None => {}
            },
            Action::Turn(forward) if p.page == YEAR => p.month = Some(panel::month_of(p, &self.settings, self.today) + if forward { 1 } else { -1 }),
            Action::Turn(forward) => p.turn(forward, if p.page == TODO { self.tasks.0.len() } else { shown.apps.as_ref().map_or(0, Vec::len) }),
            Action::Knob(i, more) => self.change(|s| s.plan.turn(i, more)),
            Action::Task(i) => self.set_tasks(|tasks, today| tasks.toggle(i, today)),
            Action::Drop(i) => {
                p.focus = None;
                if i < self.tasks.0.len() {
                    self.set_tasks(|tasks, _| _ = tasks.0.remove(i));
                }
            }
            Action::Day(day) => {
                let name = p.field.text.trim().to_owned();
                self.change(|s| s.target = Some(year::Target { day, name }));
            }
            Action::NoDay => {
                (p.focus, p.month) = (None, None);
                p.field.set("");
                self.change(|s| s.target = None);
            }
            Action::Apply if p.page == TODO => {
                let text = std::mem::take(&mut p.field).text;
                p.focus = Some(Action::Field); // de quoi enchaîner
                if self.tasks.full() {
                    p.field.set(&text);
                    p.note = Some((true, t("La liste est pleine : coche ou retire une tâche.", "The list is full: check or remove a task.").into()));
                } else if !text.trim().is_empty() {
                    self.set_tasks(|tasks, _| _ = tasks.add(&text));
                }
            }
            Action::Apply if p.page == YEAR => {
                p.focus = None;
                let name = p.field.text.trim().to_owned();
                self.change(|s| if let Some(target) = &mut s.target { target.name = name });
            }
            Action::City(i) => {
                if let Search::Found(mut list) = std::mem::take(&mut p.search) && i < list.len() {
                    let city = list.swap_remove(i);
                    p.field.set(&city.name);
                    p.focus = None;
                    self.change(|s| s.city = Some(city));
                }
            }
            Action::Apply => {
                let login = p.field.text.trim().to_owned();
                if settings::valid_login(&login) {
                    (p.note, p.focus) = (None, None);
                    p.field.set(&login);
                    self.change(|s| s.github = login);
                } else {
                    p.note = Some((true, t("Ce nom de compte n’est pas valable sur GitHub.", "This is not a valid GitHub account name.").into()));
                }
            }
            Action::Link(service) if p.wait.take() == Some(service) => {} // l'attente est annulée
            Action::Ai(source) if matches!(self.ais[source].failure, Some(Failure::Missing | Failure::Refused)) => {
                (p.wait, p.note, p.forget) = (Some(panel::guide_of(source)), None, None);
                self.change(|s| s.asleep.0[source] = false);
            }
            // Éteinte, une API garde sa clé : on propose alors de l'oublier.
            Action::Ai(source) => {
                let off = !self.settings.asleep.0[source];
                (p.note, p.forget) = (None, Some(source).filter(|_| off && usage::SOURCES[source].access == usage::Access::Key));
                self.change(|s| s.asleep.0[source] = off);
            }
            Action::Forget(source) => {
                (p.focus, p.forget, p.wait) = (None, None, None);
                if usage::save_key(source, None) {
                    p.note = Some((false, tf!("La clé d’{} est effacée de ce PC.", "The {} key has been erased from this PC.", usage::SOURCES[source].name)));
                    self.set_ai(source, Err(Failure::Missing));
                    _ = self.feeds.send(Ask::Ai(Some(source)));
                }
            }
            Action::Link(service) => match copied_link(window).filter(|link| link.0 == panel::SERVICES[service]) {
                Some(link) => self.linked(link),
                None => (p.wait, p.note) = (Some(service), None),
            },
            Action::Tile(card) => p.pick = card,
            Action::Wide(card, wide) => {
                let (size, shown) = (screen(), panel::shown(&self.settings));
                let grid = layout::grid(size.0, size.1);
                let now = &self.settings.layout;
                p.pick = card;
                if now.places[card].wide != wide {
                    // Revenir aussitôt en arrière remet aussi les autres cartes où elles étaient.
                    let new = match p.undo.take() {
                        Some((before, after)) if after == *now && before.places[card].wide == wide => before,
                        _ => now.resize(shown, grid, card, wide),
                    };
                    p.undo = Some((now.clone(), new.clone()));
                    self.change(|s| s.layout = new);
                }
            }
            Action::Corner(left, bottom) => {
                let (size, shown) = (screen(), panel::shown(&self.settings));
                let grid = layout::grid(size.0, size.1);
                let new = self.settings.layout.corner(shown, grid, left, bottom);
                self.change(|s| s.layout = new);
            }
            Action::Reset => {
                p.focus = None;
                self.change(|s| s.layout = Default::default());
            }
            Action::Visit(site) => open(panel::site(p.wait.unwrap_or_default(), site)),
            // Retrouver un lien prend du temps : on demande un second clic.
            Action::Remove(service) if confirmed != Some(service) => p.confirm = Some(service),
            Action::Remove(service) => {
                p.focus = None;
                if feeds::remove_link(panel::SERVICES[service]).is_ok() {
                    if feeds::saved_links().is_empty() {
                        self.set_agenda(Agenda::Missing);
                    }
                    _ = self.feeds.send(Ask::Refresh(AGENDA));
                }
            }
            Action::Access => open("ms-settings:privacy-notifications"),
            Action::Startup => {
                setup::set_startup(!p.startup);
                p.startup = setup::startup();
            }
            Action::Lang(lang) => {
                lang.set();
                p.note = None;
                // Une panne déjà racontée le resterait dans l'autre langue.
                if matches!(self.version, Version::Broken(_)) {
                    self.version = Version::Unknown;
                }
                self.change(|s| s.lang = Some(lang));
                self.entitle();
            }
            Action::Gh => open("https://cli.github.com/"),
            Action::Check => {
                self.version = Version::Checking;
                _ = self.feeds.send(Ask::Refresh(GENERAL));
            }
            Action::Install => self.install_update(),
            Action::News => open(format!("{}/releases/latest", update::SITE)),
            Action::Tour => p.step(0, &self.settings),
            Action::Step(step) => p.step(step, &self.settings),
            Action::Back => p.step(p.tour.unwrap_or(0).saturating_sub(1), &self.settings),
            Action::Next => {
                let at = p.tour.unwrap_or(0) + 1;
                if at == panel::steps(&self.settings).len() {
                    return self.close_panel();
                }
                p.step(at, &self.settings);
            }
        }
        self.draw_panel();
    }

    /// Télécharge la nouvelle version puis la lance : elle ferme celle-ci, prend sa place et rouvre les paramètres.
    fn install_update(&mut self) {
        let Some(update) = self.update.clone().filter(|_| !matches!(self.version, Version::Loading(_))) else { return };
        self.version = Version::Loading(update.version.clone());
        self.draw_panel();
        let hub = self.hub.0 as isize;
        std::thread::spawn(move || {
            let started = update::download(&update).and_then(|file| std::process::Command::new(file).current_dir(data_dir()).spawn().map_err(|_| t("Windows a refusé de lancer la mise à jour", "Windows refused to start the update")));
            match started {
                Ok(child) => unsafe { _ = AllowSetForegroundWindow(child.id()) },
                Err(why) => publish(hub, News::Broken(why)),
            }
        });
    }

    fn key(&mut self, key: VIRTUAL_KEY, shift: bool) {
        let Some(open) = &mut self.panel else { return };
        let p = &mut open.state;
        let typing = p.focus == Some(Action::Field);
        match (key, p.focus) {
            (VK_ESCAPE, _) if p.drag.take().is_some() => {}
            (VK_ESCAPE, _) => return self.close_panel(),
            // Les flèches déplacent d'une case la carte choisie au clavier.
            (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN, Some(Action::Tile(card))) => {
                p.pick = card;
                let (layout, size) = (&self.settings.layout, screen());
                let (shown, grid) = (panel::shown(&self.settings), layout::grid(size.0, size.1));
                let Some(place) = layout.arrange(shown, grid)[card] else { return };
                let toward = |low, high| i32::from(key == high) - i32::from(key == low);
                let (dx, dy) = (toward(VK_LEFT, VK_RIGHT), toward(VK_UP, VK_DOWN));
                let to = (place.col + if layout.left { dx } else { -dx }, place.row + if layout.bottom { -dy } else { dy });
                let layout = layout.shift(shown, grid, card, to);
                self.change(|s| s.layout = layout);
            }
            (VK_TAB, _) => {
                p.focus = panel::next(&open.zones, p.page, p.focus, shift);
                p.field.all = p.focus == Some(Action::Field);
            }
            (VK_RETURN, Some(Action::Field)) if p.page == WEATHER => return self.act(Action::City(0)),
            (VK_RETURN, Some(Action::Field)) => return self.act(Action::Apply),
            (VK_RETURN | VK_SPACE, Some(action)) if !typing => return self.act(action),
            (VK_DOWN, Some(Action::Page(n))) if n < panel::LAST => self.act(Action::Page(n + 1)),
            (VK_UP, Some(Action::Page(n))) if n > 0 => self.act(Action::Page(n - 1)),
            (VK_DOWN | VK_UP, Some(from @ (Action::Field | Action::City(_)))) => {
                let Search::Found(list) = &p.search else { return };
                let at = if let Action::City(i) = from { i + 1 } else { 0 };
                let to = if key == VK_DOWN { (at + 1).min(list.len()) } else { at.saturating_sub(1) };
                p.focus = Some(if to == 0 { Action::Field } else { Action::City(to - 1) });
            }
            (VK_LEFT, _) if typing => p.field.go(Move::Left),
            (VK_RIGHT, _) if typing => p.field.go(Move::Right),
            (VK_HOME, _) if typing => p.field.go(Move::Home),
            (VK_END, _) if typing => p.field.go(Move::End),
            (VK_DELETE, _) if typing => {
                p.field.erase(true);
                self.typed();
            }
            _ => return,
        }
        if let Some(p) = &mut self.panel {
            p.state.keys = true;
        }
        self.draw_panel();
    }

    /// Un lien d'agenda vient d'être trouvé : il est enregistré et lu tout de suite.
    fn linked(&mut self, link: (&'static str, String)) {
        if let Some(p) = &mut self.panel {
            p.state.wait = None;
            p.state.note = Some((false, tf!("{} est relié, lecture en cours.", "{} is linked, reading it now.", link.0)));
        }
        self.use_link(link);
    }

    /// Le presse-papiers a changé : regardé seulement pendant l'attente d'un lien d'agenda ou d'une clé.
    fn copied(&mut self) {
        let Some((window, wait)) = self.panel.as_ref().and_then(|p| Some((p.window, p.state.wait?))) else { return };
        let source = panel::source_of(wait);
        // L'attente d'un outil ne concerne pas le presse-papiers.
        if source.is_some_and(|i| usage::SOURCES[i].access != usage::Access::Key) {
            return;
        }
        let Some(text) = clipboard(window) else { return };
        let wrong = match source {
            Some(source) => match usage::copied_key(source, &text) {
                Some(Ok(key)) => {
                    self.use_key(source, &key);
                    None
                }
                Some(Err(())) => Some(t("Ce n’est pas la bonne clé. Relis les étapes.", "That is not the right key. Read the steps again.")),
                None => return,
            },
            None => match feeds::calendar_link(&text) {
                Some(link) => {
                    self.linked(link);
                    None
                }
                None if feeds::wrong_link(&text) => Some(t("Ce n’est pas le bon lien. Reprends celui de l’étape 4.", "That is not the right link. Use the one from step 4.")),
                None => return,
            },
        };
        if let (Some(wrong), Some(p)) = (wrong, &mut self.panel) {
            p.state.note = Some((true, wrong.into()));
        }
        self.draw_panel();
        // La fenêtre repasse devant le navigateur, sans lui prendre le clavier.
        for place in [HWND_TOPMOST, HWND_NOTOPMOST] {
            unsafe { _ = SetWindowPos(window, Some(place), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
    }

    /// Fait clignoter le curseur au rythme de Windows, tant qu'un champ est actif et que la fenêtre a le clavier.
    /// `left` : la fenêtre est en train de perdre le clavier.
    fn blink(&mut self, tick: bool, left: bool) {
        let Some(open) = &mut self.panel else { return };
        let typing = !left && open.state.focus == Some(Action::Field) && unsafe { GetFocus() } == open.window;
        let shown = typing && !(tick && open.state.caret);
        unsafe {
            match GetCaretBlinkTime() {
                time if typing && time != u32::MAX => _ = SetTimer(Some(open.window), TICK_CARET, time.max(200), None),
                _ => _ = KillTimer(Some(open.window), TICK_CARET),
            }
        }
        if open.state.caret != shown {
            open.state.caret = shown;
            self.draw_panel();
        }
    }

    /// Un caractère tapé ; les codes sous 32 sont des raccourcis (Ctrl+A, Ctrl+V, Retour arrière).
    fn letter(&mut self, code: u32) {
        let Some(open) = &mut self.panel else { return };
        let (window, p) = (open.window, &mut open.state);
        if p.focus != Some(Action::Field) {
            if code == 22 && p.page == AI {
                return self.copied();
            }
            if code == 22 && p.page == AGENDA {
                match clipboard(window).as_deref().and_then(feeds::calendar_link) {
                    Some(link) => self.linked(link),
                    None => p.note = Some((true, t("Il n’y a pas de lien d’agenda dans le presse-papiers.", "There is no calendar link in the clipboard.").into())),
                }
                self.draw_panel();
            }
            return;
        }
        match code {
            1 => p.field.all = true,
            8 => p.field.erase(false),
            22 => p.field.insert(&clipboard(window).unwrap_or_default()),
            32.. => p.field.insert(char::from_u32(code).map(String::from).unwrap_or_default().as_str()),
            _ => return,
        }
        if code != 1 {
            self.typed();
        }
        self.draw_panel();
    }

    /// Le texte du champ a changé : pour une ville, on cherche dès que la frappe s'arrête.
    fn typed(&mut self) {
        let Some(open) = &mut self.panel else { return };
        open.state.note = None;
        if open.state.page == WEATHER {
            let enough = open.state.field.text.trim().chars().count() > 1;
            open.state.search = if enough { Search::Waiting } else { Search::Idle };
            unsafe { SetTimer(Some(open.window), TICK_SEARCH, 300, None) };
        }
    }

    fn search(&mut self) {
        let Some(p) = &self.panel else { return };
        unsafe { _ = KillTimer(Some(p.window), TICK_SEARCH) };
        if matches!(p.state.search, Search::Waiting) {
            let (hub, text) = (self.hub.0 as isize, p.state.field.text.clone());
            std::thread::spawn(move || {
                let found = feeds::cities(&text);
                publish(hub, News::Cities(text, found));
            });
        }
    }

    /// La page des IA s'ouvre, ou retrouve le clavier : un outil a pu être installé ou connecté entre-temps.
    fn returned(&self) {
        if self.panel.as_ref().is_some_and(|p| p.state.page == AI) {
            _ = self.feeds.send(Ask::Ai(None));
        }
    }

    fn hover(&mut self, over: Option<Action>) {
        if let Some(p) = &mut self.panel && p.state.hover != over {
            p.state.hover = over;
            self.draw_panel();
        }
    }
}

/// Exécute `f` sur l'application, sauf si un appel est déjà en cours (message réentrant).
fn with_app(f: impl FnOnce(&mut App)) {
    APP.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut()
            && let Some(app) = a.as_mut()
        {
            f(app);
        }
    });
}

unsafe extern "system" fn hub_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    thread_local!(static TASKBAR: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    match msg {
        WM_TIMER if wp.0 == TICK_MINUTE => with_app(|a| a.minute()),
        WM_TIMER if wp.0 == TICK_WATCH => with_app(|a| a.watch()),
        WM_TIMER if wp.0 == TICK_SECOND => with_app(|a| {
            a.refresh(MUSIC);
            a.tick_second();
        }),
        WM_TIMER if wp.0 == TICK_POMODORO => with_app(|a| {
            a.tick_pomodoro();
            a.update(POMODORO);
        }),
        WM_TIMER if wp.0 == TICK_LOAD => with_app(|a| a.measure()),
        WM_TIMER if wp.0 == TICK_DEVICES => with_app(|a| {
            unsafe { _ = KillTimer(Some(hwnd), TICK_DEVICES) };
            _ = a.feeds.send(Ask::Refresh(BATTERIES));
        }),
        // Un appareil arrive ou s'en va, ou le PC passe du secteur à sa batterie : ces annonces viennent par rafales.
        WM_DEVICECHANGE => with_app(|a| a.devices()),
        WM_POWERBROADCAST if wp.0 as u32 == PBT_APMPOWERSTATUSCHANGE => with_app(|a| a.devices()),
        WM_NEWS => with_app(|a| {
            let news = std::mem::take(&mut *INBOX.lock().unwrap());
            news.into_iter().for_each(|n| a.receive(n));
        }),
        WM_OPEN => with_app(|a| a.open_panel(GENERAL)),
        WM_TRAY if lp.0 as u32 & 0xffff == NIN_BALLOONUSERCLICK => with_app(|a| match a.called {
            // La fin d'une pause se clique pour reprendre ; celle d'une séance se ferme.
            true if a.pomodoro.waiting() => a.focus(|p, plan, now| p.toggle(plan, now)),
            true => {}
            false => a.open_panel(GENERAL),
        }),
        // Clic droit, clic gauche ou clavier (Entrée, Espace) sur l'icône près de l'horloge.
        WM_TRAY if [WM_CONTEXTMENU, NIN_SELECT, NIN_SELECT | 1].contains(&(lp.0 as u32 & 0xffff)) => {
            show_menu(hwnd, POINT { x: wp.0 as i16 as i32, y: (wp.0 >> 16) as i16 as i32 }, TPM_BOTTOMALIGN)
        }
        WM_POWERBROADCAST if wp.0 as u32 == PBT_APMRESUMEAUTOMATIC => with_app(|a| {
            a.show_all();
            _ = a.feeds.send(Ask::Everything);
        }),
        WM_TIMECHANGE | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => with_app(|a| a.show_all()),
        WM_CLOSE | WM_DESTROY => unsafe { PostQuitMessage(0) },
        // L'Explorateur a redémarré et a emporté l'icône et les cartes avec lui.
        _ if msg == TASKBAR.with(|t| *t) => with_app(|a| {
            a.tray = show_tray(hwnd);
            a.hide_tip();
            a.tracked = false;
            for card in a.cards {
                unsafe { _ = DestroyWindow(card) };
            }
            if let Ok(cards) = create_cards() {
                a.cards = cards;
                a.show_all();
            }
        }),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = mouse(lp);
    let over = |a: &App, x, y| a.panel.as_ref().and_then(|p| panel::hit(&p.zones, x, y));
    match msg {
        // Le haut de la fenêtre sert à la déplacer, hors du bouton de fermeture.
        WM_NCHITTEST => {
            let mut at = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
            unsafe { _ = ScreenToClient(hwnd, &mut at) };
            let (x, y) = mouse(LPARAM((at.y as i16 as isize) << 16 | (at.x as u16 as isize)));
            let mut free = false;
            with_app(|a| free = y < 56 && over(a, x, y).is_none());
            return LRESULT(if free { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_MOUSEMOVE if unsafe { GetCapture() } == hwnd => with_app(|a| a.drag(x, y, false)),
        WM_LBUTTONUP if unsafe { GetCapture() } == hwnd => {
            with_app(|a| a.drag(x, y, true));
            unsafe { _ = ReleaseCapture() };
        }
        // Une autre fenêtre a pris la souris : la carte tenue revient à sa place.
        WM_CAPTURECHANGED => with_app(|a| {
            if a.panel.as_mut().is_some_and(|p| p.state.drag.take().is_some()) {
                a.draw_panel();
            }
        }),
        WM_MOUSEMOVE => with_app(|a| {
            let action = over(a, x, y);
            unsafe {
                if let Some(action) = action {
                    let shape = match action {
                        Action::Field => IDC_IBEAM,
                        Action::Tile(_) => IDC_SIZEALL,
                        _ => IDC_HAND,
                    };
                    SetCursor(LoadCursorW(None, shape).ok());
                }
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                _ = TrackMouseEvent(&mut track);
            }
            a.hover(action);
        }),
        WM_MOUSELEAVE => with_app(|a| a.hover(None)),
        WM_LBUTTONDOWN => with_app(|a| {
            let action = over(a, x, y);
            if let Some(Open { state, .. }) = &mut a.panel {
                let again = state.focus == Some(Action::Field);
                (state.keys, state.focus, state.field.all) = (false, None, false);
                if action == Some(Action::Field) {
                    state.point(x, again);
                }
            }
            match action {
                Some(action) => a.act(action),
                None => a.draw_panel(),
            }
            if let (Some(Action::Tile(card)), Some(p)) = (action, &mut a.panel) {
                p.state.grab(card, x, y, &a.settings, screen());
                unsafe { SetCapture(hwnd) };
            }
            a.blink(false, false);
        }),
        WM_MOUSEWHEEL => with_app(|a| {
            if let Some(p) = &mut a.panel && [NOTIFICATIONS, TODO].contains(&p.state.page) {
                p.state.turn(((wp.0 >> 16) as i16) < 0, if p.state.page == TODO { a.tasks.0.len() } else { p.apps.as_ref().map_or(0, Vec::len) });
                a.draw_panel();
            }
        }),
        WM_KEYDOWN => with_app(|a| {
            a.key(VIRTUAL_KEY(wp.0 as u16), unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0);
            a.blink(false, false);
        }),
        WM_CHAR => with_app(|a| {
            a.letter(wp.0 as u32);
            a.blink(false, false);
        }),
        WM_SETFOCUS | WM_KILLFOCUS => with_app(|a| {
            a.blink(false, msg == WM_KILLFOCUS);
            if msg == WM_SETFOCUS {
                a.returned();
            }
        }),
        WM_TIMER if wp.0 == TICK_CARET => with_app(|a| a.blink(true, false)),
        WM_CLIPBOARDUPDATE => with_app(App::copied),
        WM_TIMER if wp.0 == TICK_SEARCH => with_app(App::search),
        WM_CLOSE => with_app(App::close_panel),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

/// Le détail d'une carte ne reçoit ni souris ni clavier.
unsafe extern "system" fn tip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

unsafe extern "system" fn card_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = mouse(lp);
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => with_app(|a| {
            if let Some(card) = a.cards.iter().position(|c| *c == hwnd) {
                a.click(card, x, y);
                if a.dragging {
                    unsafe { SetCapture(hwnd) };
                }
            }
        }),
        WM_MOUSEMOVE => with_app(|a| {
            if a.dragging {
                a.set_volume(((135 - y) as f32 / 122.0).clamp(0.0, 1.0));
            } else if a.cards.iter().position(|c| *c == hwnd).is_some_and(|card| a.clickable(card, x, y)) {
                unsafe { SetCursor(LoadCursorW(None, IDC_HAND).ok()) };
            }
            if hwnd == a.cards[AI] && !a.tracked {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_HOVER | TME_LEAVE, hwndTrack: hwnd, dwHoverTime: u32::MAX };
                a.tracked = unsafe { TrackMouseEvent(&mut track) }.is_ok();
            }
        }),
        WM_MOUSEHOVER => with_app(App::show_tip),
        WM_MOUSELEAVE => with_app(|a| {
            a.tracked = false;
            a.hide_tip();
        }),
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            let mut was = false;
            with_app(|a| was = std::mem::take(&mut a.dragging));
            if was {
                unsafe { _ = ReleaseCapture() };
            }
        }
        WM_RBUTTONUP => {
            let mut at = POINT::default();
            unsafe { _ = GetCursorPos(&mut at) };
            show_menu(hwnd, at, TPM_RIGHTALIGN);
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}
