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
mod panel;
mod settings;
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
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

use cards::{Agenda, GitHub, Group, Hit, Moment, Track, Weather};
use draw::Canvas;
use feeds::Ask;
use media::Event;
use panel::{Action, Facts, Move, Panel, Search, Zone};
use settings::{City, Settings};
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
/// Largeur de chaque carte ; elles font toutes 148 de haut.
const WIDTHS: [i32; COUNT] = [COLUMN, 148, 148, COLUMN, COLUMN, 148, 148];
const STEP: i32 = 148 + MARGIN;
/// Une musique en pause reste affichée cinq minutes, le temps de pouvoir la relancer.
const LINGER: i64 = 5 * 60_000;

const TICK_MINUTE: usize = 1;
const TICK_SECOND: usize = 2;
const TICK_WATCH: usize = 3;
/// Pause dans la frappe avant de chercher une ville.
const TICK_SEARCH: usize = 4;
const WM_NEWS: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const WM_MOUSELEAVE: u32 = 0x02a3;
const CLASS: PCWSTR = w!("Luciole-carte");
const HUB: PCWSTR = w!("Luciole-hub");
const PANEL: PCWSTR = w!("Luciole-parametres");

/// Ce que les fils de fond envoient à l'affichage.
enum News {
    Track(Option<Track>),
    Weather(Weather),
    GitHub(GitHub),
    Agenda(Agenda),
    Notifications(Vec<Group>),
    Usage(Usage),
    /// Le relevé de cette carte n'a pas abouti.
    Failed(usize),
    /// Villes trouvées pour ce texte.
    Cities(String, Option<Vec<City>>),
}

/// La fenêtre des paramètres, tant qu'elle est ouverte.
struct Open {
    window: HWND,
    state: Panel,
    zones: Vec<Zone>,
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
    settings: Settings,
    failed: [bool; COUNT],
    panel: Option<Open>,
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
        let icon = LoadIconW(Some(instance.into()), PCWSTR(1 as _)).unwrap_or_default();
        for (name, proc) in [(HUB, hub_proc as unsafe extern "system" fn(_, _, _, _) -> _), (CLASS, card_proc), (PANEL, panel_proc)] {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: name, hCursor: LoadCursorW(None, IDC_ARROW)?, hIcon: icon, ..Default::default() });
        }
        // Fenêtre invisible qui reçoit minuteurs et annonces système ; elle survit à un redémarrage de l'Explorateur.
        let hub = CreateWindowExW(WS_EX_TOOLWINDOW, HUB, HUB, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance.into()), None)?;
        let target = hub.0 as isize;
        let settings = Settings::load();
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
            usage: usage::load(),
            percents: (None, None),
            journal: feeds::journal(),
            journal_state: None,
            tray: show_tray(hub),
            settings,
            failed: [false; COUNT],
            panel: None,
        };
        app.show_all();
        app.watch_or_rest();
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

/// Le menu de Luciole, le même sur les cartes et sur l'icône près de l'horloge.
fn show_menu(owner: HWND, at: POINT, align: TRACK_POPUP_MENU_FLAGS) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let link = copied_link(owner);
        _ = AppendMenuW(menu, MF_STRING, 3, w!("Paramètres"));
        if link.is_some() {
            _ = AppendMenuW(menu, MF_STRING, 2, w!("Utiliser le lien d’agenda copié"));
        }
        _ = AppendMenuW(menu, MF_STRING, 1, w!("Quitter Luciole"));
        _ = SetForegroundWindow(owner); // sans quoi le menu ne se ferme pas au clic ailleurs
        match (TrackPopupMenu(menu, TPM_RETURNCMD | align, at.x, at.y, None, owner, None).0, link) {
            (1, _) => PostQuitMessage(0),
            (2, Some(link)) => with_app(|a| a.use_link(link)),
            (3, _) => with_app(App::open_panel),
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

/// Le seul endroit où l'application écrit : paramètres, liens d'agenda et dernier relevé de Claude.
fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Luciole")
}

fn create_cards() -> Result<[HWND; COUNT]> {
    unsafe {
        // Appartenir au bureau garde les cartes juste au-dessus de lui, y compris après « Afficher le bureau ».
        let desktop = FindWindowW(w!("Progman"), None).ok();
        let instance = GetModuleHandleW(None)?;
        let mut cards = [HWND::default(); COUNT];
        for (card, width) in cards.iter_mut().zip(WIDTHS) {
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

fn clipboard(owner: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(owner)).ok()?;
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

/// Rangée et abscisse des cartes visibles, sans trou : les petites vont par deux, et une petite seule se cale à droite.
fn layout(visible: [bool; COUNT]) -> [Option<(i32, i32)>; COUNT] {
    let mut places = [None; COUNT];
    let mut row = 0;
    for card in 0..COUNT {
        if !visible[card] || places[card].is_some() {
            continue;
        }
        places[card] = Some((row, 0));
        if WIDTHS[card] < COLUMN {
            match (card + 1..COUNT).find(|c| visible[*c] && WIDTHS[*c] < COLUMN) {
                Some(mate) => places[mate] = Some((row, COLUMN - WIDTHS[mate])),
                None => places[card] = Some((row, COLUMN - WIDTHS[card])),
            }
        }
        row += 1;
    }
    places
}

/// Remet une image à Windows, qui la conserve : aucun tampon ne reste de notre côté.
fn present(window: HWND, image: &Canvas) {
    unsafe {
        let size = SIZE { cx: image.w, cy: image.h };
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: image.w, biHeight: -image.h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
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
        self.tick_minute();
        self.tick_second();
        self.percents = cards::usage_now(&self.usage, local_minutes());
        (0..COUNT).for_each(|card| self.show(card));
        self.arrange();
        self.draw_panel();
    }

    fn visible(&self, card: usize) -> bool {
        !self.settings.hidden[card]
            && match card {
                MUSIC => self.music.is_some(),
                NOTIFICATIONS => !self.groups.is_empty(),
                _ => true,
            }
    }

    /// Dessin d'une carte à cet instant. Celles qui se cachent faute de contenu ont aussi un dessin, pour les paramètres.
    fn image(&self, card: usize) -> Canvas {
        match card {
            MUSIC => match (&self.music, &self.track) {
                (Some(base), Some(t)) => cards::music(base, t, now_ms()),
                _ => {
                    let nothing = Track { title: "Rien en lecture".into(), artist: "Spotify".into(), ..Default::default() };
                    cards::music(&cards::music_base(&nothing), &nothing, 0)
                }
            },
            CLOCK => {
                let t = unsafe { GetLocalTime() };
                cards::clock(&Moment { hour: t.wHour, minute: t.wMinute, weekday: t.wDayOfWeek, day: t.wDay, month: t.wMonth })
            }
            WEATHER => cards::weather(self.weather.as_ref()),
            AGENDA => cards::agenda(&self.agenda, local_minutes()),
            NOTIFICATIONS => cards::notifications(&self.groups),
            GITHUB => cards::github(self.github.as_ref()),
            _ => cards::claude(self.percents),
        }
    }

    /// Redessine une carte, et la fenêtre des paramètres si elle en montre l'aperçu.
    fn show(&self, card: usize) {
        if self.visible(card) {
            present(self.cards[card], &self.image(card));
        }
    }

    fn update(&mut self, card: usize) {
        self.show(card);
        if self.panel.as_ref().is_some_and(|p| p.state.page == card) {
            self.draw_panel();
        }
    }

    /// Place les cartes en haut à droite, sans trou pour celles qui sont cachées, tout en bas de la pile de fenêtres.
    fn arrange(&self) {
        let mut area = RECT::default();
        unsafe { _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut area as *mut _ as _), Default::default()) };
        for (window, place) in self.cards.iter().zip(layout(std::array::from_fn(|card| self.visible(card)))) {
            let (row, x) = place.unwrap_or_default();
            let flags = SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | if place.is_some() { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
            unsafe { _ = SetWindowPos(*window, Some(HWND_BOTTOM), area.right - MARGIN - COLUMN + x, area.top + MARGIN + row * STEP, 0, 0, flags) };
        }
    }

    /// Prochain réveil : au changement de minute.
    fn tick_minute(&self) {
        let t = unsafe { GetLocalTime() };
        let left = 60_000 - (t.wSecond as u32 * 1000 + t.wMilliseconds as u32);
        unsafe { SetCoalescableTimer(Some(self.hub), TICK_MINUTE, left + 15, None, 100) };
    }

    /// Surveille l'arrivée de notifications, sauf si leur carte est cachée.
    fn watch_or_rest(&self) {
        unsafe {
            if self.settings.hidden[NOTIFICATIONS] {
                _ = KillTimer(Some(self.hub), TICK_WATCH);
            } else {
                SetCoalescableTimer(Some(self.hub), TICK_WATCH, 2000, None, 1000);
            }
        }
    }

    /// Changement de minute : l'heure, le compte à rebours de l'agenda et, plus rarement, la remise à zéro de Claude.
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
        self.show_claude();
    }

    fn show_claude(&mut self) {
        let percents = cards::usage_now(&self.usage, local_minutes());
        if percents != self.percents {
            self.percents = percents;
            self.update(CLAUDE);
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
            News::Usage(_) => Some(CLAUDE),
            News::Notifications(_) => Some(NOTIFICATIONS),
            _ => None,
        };
        if let Some(card) = source.filter(|c| self.failed[*c]) {
            self.failed[card] = false;
            self.draw_panel();
        }
        match news {
            News::Failed(card) => {
                self.failed[card] = true;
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
                self.agenda = a;
                if let Some(p) = self.panel.as_mut().filter(|p| p.state.page == AGENDA) {
                    p.state.note = None;
                }
                self.update(AGENDA);
            }
            News::Usage(usage) => {
                self.usage = usage;
                self.show_claude();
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

    /// Enregistre le lien copié et relit l'agenda.
    fn use_link(&mut self, link: (&'static str, String)) {
        if feeds::save_link(link).is_ok() {
            if matches!(self.agenda, Agenda::Missing) {
                self.agenda = Agenda::Waiting;
                self.update(AGENDA);
            }
            _ = self.feeds.send(Ask::Refresh(AGENDA));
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

/// La fenêtre des paramètres.
impl App {
    fn open_panel(&mut self) {
        unsafe {
            if self.panel.is_none() {
                let mut area = RECT::default();
                _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut area as *mut _ as _), Default::default());
                let (x, y) = ((area.left + area.right - panel::WIDTH) / 2, (area.top + area.bottom - panel::HEIGHT) / 2);
                let instance = GetModuleHandleW(None).ok().map(Into::into);
                let Ok(window) = CreateWindowExW(WS_EX_LAYERED | WS_EX_APPWINDOW, PANEL, w!("Paramètres de Luciole"), WS_POPUP | WS_SYSMENU, x, y, panel::WIDTH, panel::HEIGHT, None, None, instance, None) else { return };
                let mut state = Panel { startup: settings::startup(), ..Default::default() };
                state.enter(WEATHER, &self.settings);
                self.panel = Some(Open { window, state, zones: Vec::new() });
                self.draw_panel();
            }
            if let Some(p) = &self.panel {
                _ = ShowWindow(p.window, SW_SHOW);
                _ = SetForegroundWindow(p.window);
            }
        }
    }

    fn close_panel(&mut self) {
        if let Some(p) = self.panel.take() {
            unsafe { _ = DestroyWindow(p.window) };
        }
    }

    fn draw_panel(&mut self) {
        let Some(p) = &self.panel else { return };
        let page = p.state.page;
        let links = feeds::saved_links();
        let facts = Facts {
            settings: &self.settings,
            card: (page < COUNT).then(|| self.image(page)),
            agenda: &self.agenda,
            linked: panel::SERVICES.map(|service| links.iter().any(|(s, _)| *s == service)),
            login: self.github.as_ref().map(|g| g.login.as_str()),
            failed: self.failed,
        };
        let (image, zones) = panel::view(&p.state, &facts);
        present(p.window, &image);
        if let Some(p) = &mut self.panel {
            p.zones = zones;
        }
    }

    /// Enregistre un changement, prévient les relevés et remet le bureau en ordre.
    fn change(&mut self, edit: impl FnOnce(&mut Settings)) {
        let old = self.settings.clone();
        edit(&mut self.settings);
        if self.settings == old {
            return;
        }
        if self.settings.save().is_err() && let Some(p) = &mut self.panel {
            p.state.note = Some((true, "Impossible d’enregistrer sur ce PC.".into()));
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
            Action::Page(page) => p.enter(page, &self.settings),
            Action::Field => p.field.all = true,
            Action::Show(card) => self.change(|s| s.hidden[card] ^= true),
            Action::App(app) => self.change(|s| s.muted[app] ^= true),
            Action::City(i) => {
                if let Search::Found(mut list) = std::mem::take(&mut p.search) && i < list.len() {
                    let city = list.swap_remove(i);
                    p.field.set(&city.name);
                    p.focus = None;
                    self.change(|s| s.city = city);
                }
            }
            Action::Apply => {
                let login = p.field.text.trim().to_owned();
                if settings::valid_login(&login) {
                    (p.note, p.focus) = (None, None);
                    p.field.set(&login);
                    self.change(|s| s.github = login);
                } else {
                    p.note = Some((true, "Ce nom de compte n’est pas valable sur GitHub.".into()));
                }
            }
            Action::Paste(asked) => match clipboard(window).as_deref().and_then(feeds::calendar_link) {
                Some(link) => {
                    let other = if link.0 == panel::SERVICES[asked] { "" } else { " C’est un lien d’un autre service, il est rangé à sa place." };
                    p.note = Some((false, format!("Lien {} enregistré, lecture en cours.{other}", link.0)));
                    self.use_link(link);
                }
                None => p.note = Some((true, "Il n’y a pas de lien iCal dans le presse-papiers. Copie d’abord le lien, puis reviens ici.".into())),
            },
            Action::Where(service) => {
                let (page, path) = [
                    ("https://calendar.google.com/calendar/r/settings", "Dans Google Agenda : choisis ton agenda à gauche, puis copie l’« Adresse secrète au format iCal »."),
                    ("https://outlook.office.com/calendar/", "Dans Outlook : Paramètres, Calendrier, Calendriers partagés, « Publier un calendrier », puis copie le lien ICS."),
                ][service];
                p.note = Some((false, path.into()));
                open(page);
            }
            // Retrouver un lien prend du temps : on demande un second clic.
            Action::Remove(service) if confirmed != Some(service) => p.confirm = Some(service),
            Action::Remove(service) => {
                p.focus = None;
                if feeds::remove_link(panel::SERVICES[service]).is_ok() {
                    if feeds::saved_links().is_empty() {
                        self.agenda = Agenda::Missing;
                        self.show(AGENDA);
                    }
                    _ = self.feeds.send(Ask::Refresh(AGENDA));
                }
            }
            Action::Access => open("ms-settings:privacy-notifications"),
            Action::Startup => {
                settings::set_startup(!p.startup);
                p.startup = settings::startup();
            }
        }
        self.draw_panel();
    }

    fn key(&mut self, key: VIRTUAL_KEY, shift: bool) {
        let Some(open) = &mut self.panel else { return };
        let p = &mut open.state;
        let typing = p.focus == Some(Action::Field);
        match (key, p.focus) {
            (VK_ESCAPE, _) => return self.close_panel(),
            (VK_TAB, _) => {
                p.focus = panel::next(&open.zones, p.page, p.focus, shift);
                p.field.all = p.focus == Some(Action::Field);
            }
            (VK_RETURN, Some(Action::Field)) if p.page == GITHUB => return self.act(Action::Apply),
            (VK_RETURN, Some(Action::Field)) => return self.act(Action::City(0)),
            (VK_RETURN | VK_SPACE, Some(action)) if !typing => return self.act(action),
            (VK_DOWN, Some(Action::Page(n))) if n < panel::GENERAL => self.act(Action::Page(n + 1)),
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

    /// Un caractère tapé ; les codes sous 32 sont des raccourcis (Ctrl+A, Ctrl+V, Retour arrière).
    fn letter(&mut self, code: u32) {
        let Some(open) = &mut self.panel else { return };
        let (window, p) = (open.window, &mut open.state);
        if p.focus != Some(Action::Field) {
            if code == 22 && p.page == AGENDA {
                self.act(Action::Paste(0));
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

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let over = |a: &App, x, y| a.panel.as_ref().and_then(|p| panel::hit(&p.zones, x, y));
    match msg {
        // Le haut de la fenêtre sert à la déplacer, hors du bouton de fermeture.
        WM_NCHITTEST => {
            let mut at = POINT { x, y };
            unsafe { _ = ScreenToClient(hwnd, &mut at) };
            let mut free = false;
            with_app(|a| free = at.y < 56 && over(a, at.x, at.y).is_none());
            return LRESULT(if free { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_MOUSEMOVE => with_app(|a| {
            let action = over(a, x, y);
            unsafe {
                if let Some(action) = action {
                    SetCursor(LoadCursorW(None, if action == Action::Field { IDC_IBEAM } else { IDC_HAND }).ok());
                }
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                _ = TrackMouseEvent(&mut track);
            }
            a.hover(action);
        }),
        WM_MOUSELEAVE => with_app(|a| a.hover(None)),
        WM_LBUTTONDOWN => with_app(|a| {
            let action = over(a, x, y);
            if let Some(p) = &mut a.panel {
                (p.state.keys, p.state.focus, p.state.field.all) = (false, None, false);
            }
            match action {
                Some(action) => a.act(action),
                None => a.draw_panel(),
            }
        }),
        WM_KEYDOWN => with_app(|a| a.key(VIRTUAL_KEY(wp.0 as u16), unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0)),
        WM_CHAR => with_app(|a| a.letter(wp.0 as u32)),
        WM_TIMER if wp.0 == TICK_SEARCH => with_app(App::search),
        WM_CLOSE => with_app(App::close_panel),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disposition() {
        let all = [true; COUNT];
        assert_eq!(layout(all), [Some((0, 0)), Some((1, 0)), Some((1, 162)), Some((2, 0)), Some((3, 0)), Some((4, 0)), Some((4, 162))]);
        let without = |hidden: &[usize]| layout(std::array::from_fn(|c| !hidden.contains(&c)));
        // Sans l'heure ni Claude, la météo et GitHub partagent une rangée.
        assert_eq!(without(&[MUSIC, CLOCK, CLAUDE]), [None, None, Some((0, 0)), Some((1, 0)), Some((2, 0)), Some((0, 162)), None]);
        // Une petite carte seule reste contre le bord de l'écran.
        assert_eq!(without(&[CLOCK, GITHUB, CLAUDE])[WEATHER], Some((1, 162)));
        assert_eq!(layout([false; COUNT]), [None; COUNT]);
    }
}
