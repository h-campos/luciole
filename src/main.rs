//! Luciole, widgets de bureau : une petite fenêtre par carte, posée au-dessus du fond d'écran et sous les autres fenêtres.
//! Rien ne tourne en continu : on redessine au changement de minute, ou quand une source signale du nouveau.
#![windows_subsystem = "windows"]

mod agenda;
mod cards;
mod draw;
mod feeds;
mod http;
mod media;
mod origin;
mod usage;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::Sender;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

use cards::{Agenda, GitHub, Group, Hit, Moment, Track, Weather};
use draw::Canvas;
use feeds::Ask;
use media::Event;
use usage::Usage;

const MARGIN: i32 = 14;
const COLUMN: i32 = 310;
const MUSIC: usize = 0;
const CLOCK: usize = 1;
const WEATHER: usize = 2;
const AGENDA: usize = 3;
const NOTIFICATIONS: usize = 4;
const GITHUB: usize = 5;
const CLAUDE: usize = 6;
const COUNT: usize = 7;
/// Rangée, abscisse et largeur de chaque carte ; elles font toutes 148 de haut.
const LAYOUT: [(usize, i32, i32); COUNT] = [(0, 0, 310), (1, 0, 148), (1, 162, 148), (2, 0, 310), (3, 0, 310), (4, 0, 148), (4, 162, 148)];
const ROWS: usize = 5;
const STEP: i32 = 148 + MARGIN;
/// Une musique en pause reste affichée cinq minutes, le temps de pouvoir la relancer.
const LINGER: i64 = 5 * 60_000;

const TICK_MINUTE: usize = 1;
const TICK_SECOND: usize = 2;
const TICK_WATCH: usize = 3;
const WM_NEWS: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const CLASS: PCWSTR = w!("Luciole-carte");
const HUB: PCWSTR = w!("Luciole-hub");

/// Ce que les fils de fond envoient à l'affichage.
enum News {
    Track(Option<Track>),
    Weather(Weather),
    GitHub(GitHub),
    Agenda(Agenda),
    Notifications(Vec<Group>),
    Usage(Usage),
}

type Percents = (Option<u32>, Option<u32>);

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
    usage: Usage,
    /// Pourcentages actuellement à l'écran.
    percents: Percents,
    /// Journal de la base des notifications de Windows, et son dernier état connu.
    journal: PathBuf,
    journal_state: Option<(u64, SystemTime)>,
    /// L'icône près de l'horloge est en place.
    tray: bool,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });
static INBOX: Mutex<Vec<News>> = Mutex::new(Vec::new());

fn main() -> Result<()> {
    unsafe {
        if FindWindowW(HUB, None).is_ok() {
            return Ok(()); // déjà lancé
        }
        _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        be_quiet();

        let instance = GetModuleHandleW(None)?;
        for (name, proc) in [(HUB, hub_proc as unsafe extern "system" fn(_, _, _, _) -> _), (CLASS, card_proc)] {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: name, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() });
        }
        // Fenêtre invisible qui reçoit minuteurs et annonces système ; elle survit à un redémarrage de l'Explorateur.
        let hub = CreateWindowExW(WS_EX_TOOLWINDOW, HUB, HUB, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance.into()), None)?;
        let target = hub.0 as isize;
        let publish = move |news| {
            INBOX.lock().unwrap().push(news);
            _ = PostMessageW(Some(HWND(target as _)), WM_NEWS, WPARAM(0), LPARAM(0));
        };
        let mut app = App {
            hub,
            cards: create_cards()?,
            media: media::start(move |track| publish(News::Track(track))),
            feeds: feeds::start(publish),
            track: None,
            music: None,
            played: 0,
            dragging: false,
            weather: None,
            github: None,
            agenda: if feeds::saved_links().is_empty() { Agenda::Missing } else { Agenda::Waiting },
            groups: Vec::new(),
            usage: usage::load(),
            percents: (None, None),
            journal: feeds::journal(),
            journal_state: None,
            tray: show_tray(hub),
        };
        app.show_all();
        SetCoalescableTimer(Some(hub), TICK_WATCH, 2000, None, 1000);
        APP.set(Some(app));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
        _ = Shell_NotifyIconW(NIM_DELETE, &tray_icon(hub));
    }
    Ok(())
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

/// Le menu de Luciole, le même sur les cartes et sur l'icône près de l'horloge.
fn show_menu(owner: HWND, at: POINT, align: TRACK_POPUP_MENU_FLAGS) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let link = copied_link(owner);
        if link.is_some() {
            _ = AppendMenuW(menu, MF_STRING, 2, w!("Utiliser le lien d’agenda copié"));
        }
        _ = AppendMenuW(menu, MF_STRING, 1, w!("Quitter Luciole"));
        _ = SetForegroundWindow(owner); // sans quoi le menu ne se ferme pas au clic ailleurs
        match (TrackPopupMenu(menu, TPM_RETURNCMD | align, at.x, at.y, None, owner, None).0, link) {
            (1, _) => PostQuitMessage(0),
            (2, Some(link)) => with_app(|a| a.use_link(link)),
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

/// Le seul endroit où l'application écrit : lien de l'agenda et dernier relevé de Claude.
fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Luciole")
}

fn create_cards() -> Result<[HWND; COUNT]> {
    unsafe {
        // Appartenir au bureau garde les cartes juste au-dessus de lui, y compris après « Afficher le bureau ».
        let desktop = FindWindowW(w!("Progman"), None).ok();
        let instance = GetModuleHandleW(None)?;
        let mut cards = [HWND::default(); COUNT];
        for (card, (_, _, width)) in cards.iter_mut().zip(LAYOUT) {
            let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            *card = CreateWindowExW(style, CLASS, CLASS, WS_POPUP, 0, 0, width, 148, desktop, None, Some(instance.into()), None)?;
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

/// Lien d'agenda présent dans le presse-papiers, s'il n'est pas déjà enregistré.
fn copied_link(owner: HWND) -> Option<(&'static str, String)> {
    let text = unsafe {
        OpenClipboard(Some(owner)).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT.0 as u32).ok().and_then(|h| {
            let memory = HGLOBAL(h.0);
            let at = GlobalLock(memory) as *const u16;
            let text = (!at.is_null()).then(|| PCWSTR(at).to_string().ok()).flatten();
            _ = GlobalUnlock(memory);
            text
        });
        _ = CloseClipboard();
        text?
    };
    feeds::calendar_link(&text).filter(|link| !feeds::saved_links().contains(link))
}

impl App {
    fn show_all(&mut self) {
        self.show_clock();
        self.show_music();
        self.present(WEATHER, &cards::weather(self.weather.as_ref()));
        self.present(AGENDA, &cards::agenda(&self.agenda, local_minutes()));
        if self.visible(NOTIFICATIONS) {
            self.present(NOTIFICATIONS, &cards::notifications(&self.groups));
        }
        self.present(GITHUB, &cards::github(self.github.as_ref()));
        self.percents = cards::usage_now(&self.usage, local_minutes());
        self.present(CLAUDE, &cards::claude(self.percents));
        self.arrange();
    }

    fn visible(&self, card: usize) -> bool {
        match card {
            MUSIC => self.music.is_some(),
            NOTIFICATIONS => !self.groups.is_empty(),
            _ => true,
        }
    }

    /// Place les cartes en haut à droite, sans trou pour celles qui sont cachées, tout en bas de la pile de fenêtres.
    fn arrange(&self) {
        let mut area = RECT::default();
        unsafe { _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut area as *mut _ as _), Default::default()) };
        let mut top = area.top + MARGIN;
        for row in 0..ROWS {
            let mut used = false;
            for card in (0..COUNT).filter(|c| LAYOUT[*c].0 == row) {
                let visible = self.visible(card);
                used |= visible;
                let flags = SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | if visible { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
                unsafe { _ = SetWindowPos(self.cards[card], Some(HWND_BOTTOM), area.right - MARGIN - COLUMN + LAYOUT[card].1, top, 0, 0, flags) };
            }
            if used {
                top += STEP;
            }
        }
    }

    fn show_clock(&self) {
        let t = unsafe { GetLocalTime() };
        self.present(CLOCK, &cards::clock(&Moment { hour: t.wHour, minute: t.wMinute, weekday: t.wDayOfWeek, day: t.wDay, month: t.wMonth }));
        let left = 60_000 - (t.wSecond as u32 * 1000 + t.wMilliseconds as u32);
        unsafe { SetCoalescableTimer(Some(self.hub), TICK_MINUTE, left + 15, None, 100) };
    }

    /// Changement de minute : l'heure, le compte à rebours de l'agenda et, plus rarement, la remise à zéro de Claude.
    fn minute(&mut self) {
        self.show_clock();
        if !self.tray {
            self.tray = show_tray(self.hub);
        }
        if self.track.as_ref().is_some_and(|t| !t.playing) {
            self.update_music();
        }
        if matches!(self.agenda, Agenda::Ready(..)) {
            self.present(AGENDA, &cards::agenda(&self.agenda, local_minutes()));
        }
        self.show_claude();
    }

    fn show_claude(&mut self) {
        let percents = cards::usage_now(&self.usage, local_minutes());
        if percents != self.percents {
            self.percents = percents;
            self.present(CLAUDE, &cards::claude(percents));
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
        match news {
            News::Track(track) => {
                if [&self.track, &track].into_iter().flatten().any(|t| t.playing) {
                    self.played = now_ms();
                }
                self.track = track;
                self.update_music();
            }
            News::Weather(w) => {
                self.present(WEATHER, &cards::weather(Some(&w)));
                self.weather = Some(w);
            }
            News::GitHub(g) => {
                self.present(GITHUB, &cards::github(Some(&g)));
                self.github = Some(g);
            }
            News::Agenda(a) => {
                self.present(AGENDA, &cards::agenda(&a, local_minutes()));
                self.agenda = a;
            }
            News::Usage(usage) => {
                self.usage = usage;
                self.show_claude();
            }
            News::Notifications(groups) => {
                if groups != self.groups {
                    let was = self.visible(NOTIFICATIONS);
                    self.groups = groups;
                    if self.visible(NOTIFICATIONS) {
                        self.present(NOTIFICATIONS, &cards::notifications(&self.groups));
                    }
                    if was != self.visible(NOTIFICATIONS) {
                        self.arrange();
                    }
                }
            }
        }
    }

    /// Enregistre le lien copié et relit l'agenda.
    fn use_link(&mut self, link: (&'static str, String)) {
        if feeds::save_link(link).is_ok() {
            if matches!(self.agenda, Agenda::Missing) {
                self.agenda = Agenda::Waiting;
                self.present(AGENDA, &cards::agenda(&self.agenda, local_minutes()));
            }
            _ = self.feeds.send(Ask::Agenda);
        }
    }

    /// Après un changement de morceau, d'état ou de volume : redessine la carte, la montre ou la cache.
    fn update_music(&mut self) {
        let (was, now) = (self.visible(MUSIC), now_ms());
        self.music = self.track.as_ref().filter(|t| t.playing || now - self.played < LINGER).map(cards::music_base);
        self.show_music();
        if was != self.visible(MUSIC) {
            self.arrange();
        }
    }

    fn show_music(&self) {
        let now = now_ms();
        let mut wait = None;
        if let (Some(base), Some(t)) = (&self.music, &self.track) {
            self.present(MUSIC, &cards::music(base, t, now));
            wait = (t.playing && t.position_at(now) < t.duration).then(|| 1000 - (t.position_at(now) % 1000) as u32 + 10);
        }
        unsafe {
            match wait {
                Some(wait) => _ = SetCoalescableTimer(Some(self.hub), TICK_SECOND, wait, None, 100),
                None => _ = KillTimer(Some(self.hub), TICK_SECOND),
            }
        }
    }

    /// Remet l'image d'une carte à Windows, qui la conserve : aucun tampon ne reste de notre côté.
    fn present(&self, card: usize, image: &Canvas) {
        unsafe {
            let size = SIZE { cx: image.w, cy: image.h };
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: image.w, biHeight: -image.h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) else { return };
            std::ptr::copy_nonoverlapping(image.px.as_ptr(), bits as *mut u32, image.px.len());
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bitmap.into());
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
            _ = UpdateLayeredWindow(self.cards[card], None, None, Some(&size), Some(dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
            SelectObject(dc, old);
            _ = DeleteDC(dc);
            _ = DeleteObject(bitmap.into());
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
            MUSIC => cards::music_hit(x, y).is_some(),
            NOTIFICATIONS => cards::notification_hit(y).is_some_and(|i| i < self.groups.len()),
            AGENDA | GITHUB | CLAUDE => true,
            _ => false,
        }
    }

    fn click(&mut self, card: usize, x: i32, y: i32) {
        match card {
            MUSIC => {
                if let Some(hit) = cards::music_hit(x, y) {
                    self.click_music(hit);
                }
            }
            // Un nouveau lien dans le presse-papiers passe avant tout ; sinon on ouvre l'agenda, ou la page où copier le lien.
            AGENDA => match (copied_link(self.hub), &self.agenda) {
                (Some(link), _) => self.use_link(link),
                (None, Agenda::Missing | Agenda::Ready(_, Some("Google"))) => open("https://calendar.google.com/calendar/r/settings"),
                (None, Agenda::Ready(_, Some(_))) => open("https://outlook.office.com/calendar/"),
                (None, _) => open("https://calendar.notion.so/"),
            },
            NOTIFICATIONS => {
                if let Some(group) = cards::notification_hit(y).and_then(|i| self.groups.get(i)) {
                    open(group.open.as_str());
                    _ = self.feeds.send(Ask::Dismiss(group.ids.clone()));
                }
            }
            GITHUB => open("https://github.com/"),
            CLAUDE => open("https://claude.ai/settings/usage"),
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
        WM_TIMER if wp.0 == TICK_SECOND => with_app(|a| a.show_music()),
        WM_NEWS => with_app(|a| {
            let news = std::mem::take(&mut *INBOX.lock().unwrap());
            news.into_iter().for_each(|n| a.receive(n));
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

unsafe extern "system" fn card_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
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
