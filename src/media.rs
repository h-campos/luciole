//! Lecture de Spotify via le lecteur média de Windows, et de son volume via le mélangeur audio.
//! Tout se passe dans un fil dédié : ces appels peuvent bloquer, et la fenêtre partage la file
//! d'entrée de l'Explorateur, qu'un blocage gèlerait aussi.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::{IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eMultimedia, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::core::{Interface, PWSTR, Result, RuntimeType};

use crate::cards::{COVER_CELLS, Track};
use crate::now_ms;

/// Écart entre l'origine des dates Windows (1601) et Unix (1970), en ms.
const EPOCH_1601: i64 = 11_644_473_600_000;

pub enum Event {
    Sessions,
    Track,
    Playback,
    Previous,
    Toggle,
    Next,
    Volume(f32),
}

/// Démarre le fil. `publish` est appelé à chaque changement d'état, `None` quand Spotify est fermé.
pub fn start(publish: impl Fn(Option<Track>) + Send + 'static) -> Sender<Event> {
    let (tx, rx) = channel();
    let events = tx.clone();
    std::thread::Builder::new().stack_size(256 * 1024).spawn(move || run(events, rx, publish)).expect("fil média");
    tx
}

fn run(tx: Sender<Event>, rx: Receiver<Event>, publish: impl Fn(Option<Track>)) {
    unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
    let Ok(manager) = Manager::RequestAsync().and_then(|op| op.join()) else { return };
    _ = manager.SessionsChanged(&forward(&tx, || Event::Sessions));

    let mut link = find(&manager).and_then(|s| Link::new(s, &tx));
    let mut track = link.as_ref().and_then(|l| read(&l.session));
    publish(track.clone());

    while let Ok(first) = rx.recv() {
        // Un changement de morceau déclenche plusieurs signaux d'affilée : on les regroupe.
        let mut batch = vec![first];
        if matches!(batch[0], Event::Sessions | Event::Track | Event::Playback) {
            std::thread::sleep(Duration::from_millis(80));
        }
        batch.extend(rx.try_iter());

        let (mut sessions, mut reload, mut playback, mut level) = (false, false, false, None);
        let session = link.as_ref().map(|l| &l.session);
        for event in batch {
            match event {
                Event::Sessions => sessions = true,
                Event::Track => reload = true,
                Event::Playback => playback = true,
                Event::Volume(v) => level = Some(v),
                Event::Previous => _ = session.map(|s| s.TrySkipPreviousAsync()),
                Event::Toggle => _ = session.map(|s| s.TryTogglePlayPauseAsync()),
                Event::Next => _ = session.map(|s| s.TrySkipNextAsync()),
            }
        }
        if let Some(v) = level {
            _ = volume(Some(v));
        }
        if sessions {
            drop(link.take()); // se désabonne
            link = find(&manager).and_then(|s| Link::new(s, &tx));
            reload = true;
        }
        if reload {
            track = link.as_ref().and_then(|l| read(&l.session));
        } else if playback && let (Some(l), Some(t)) = (&link, &mut track) {
            _ = timeline(&l.session, t);
        }
        if reload || playback {
            publish(track.clone());
        }
    }
}

/// Relaie un signal de Windows vers le fil média.
fn forward<S: RuntimeType + 'static, A: RuntimeType + 'static>(tx: &Sender<Event>, event: fn() -> Event) -> TypedEventHandler<S, A> {
    let tx = tx.clone();
    TypedEventHandler::new(move |_, _| {
        _ = tx.send(event());
        Ok(())
    })
}

fn is_spotify(name: &str) -> bool {
    name.to_lowercase().contains("spotify")
}

fn find(manager: &Manager) -> Option<Session> {
    manager.GetSessions().ok()?.into_iter().find(|s| s.SourceAppUserModelId().is_ok_and(|id| is_spotify(&id.to_string_lossy())))
}

/// Spotify et les signaux auxquels on s'est abonné. Windows signale chaque lecteur qui s'ouvre ou se ferme, même
/// un autre : sans désabonnement, chacun laisserait trois abonnements de plus en mémoire.
struct Link {
    session: Session,
    signals: [i64; 3],
}

impl Link {
    fn new(session: Session, tx: &Sender<Event>) -> Option<Self> {
        let signals = [
            session.MediaPropertiesChanged(&forward(tx, || Event::Track)).ok()?,
            session.PlaybackInfoChanged(&forward(tx, || Event::Playback)).ok()?,
            session.TimelinePropertiesChanged(&forward(tx, || Event::Playback)).ok()?,
        ];
        Some(Self { session, signals })
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let [track, playback, timeline] = self.signals;
        _ = self.session.RemoveMediaPropertiesChanged(track);
        _ = self.session.RemovePlaybackInfoChanged(playback);
        _ = self.session.RemoveTimelinePropertiesChanged(timeline);
    }
}

fn read(session: &Session) -> Option<Track> {
    let info = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let mut track = Track { title: info.Title().ok()?.to_string_lossy(), artist: info.Artist().ok()?.to_string_lossy(), cover: cover(&info).ok(), ..Default::default() };
    _ = timeline(session, &mut track);
    Some(track)
}

fn timeline(session: &Session, track: &mut Track) -> Result<()> {
    track.volume = volume(None);
    let playing = session.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
    let t = session.GetTimelineProperties()?;
    let stamp = t.LastUpdatedTime()?.universal_time / 10_000 - EPOCH_1601;
    track.update(playing, t.Position()?.duration / 10_000, t.EndTime()?.duration / 10_000, stamp, now_ms());
    Ok(())
}

/// Pochette réduite à 41 x 41 couleurs, contraste légèrement renforcé pour rester lisible en points.
fn cover(info: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties) -> Result<Vec<u32>> {
    let stream = info.Thumbnail()?.OpenReadAsync()?.join()?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let (w, h) = (decoder.PixelWidth()?.max(1), decoder.PixelHeight()?.max(1));
    let short = w.min(h);
    let (sw, sh) = ((w * 41).div_ceil(short), (h * 41).div_ceil(short));
    let scale = BitmapTransform::new()?;
    scale.SetScaledWidth(sw)?;
    scale.SetScaledHeight(sh)?;
    scale.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    let data = decoder
        .GetPixelDataTransformedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Ignore, &scale, ExifOrientationMode::IgnoreExifOrientation, ColorManagementMode::DoNotColorManage)?
        .join()?
        .DetachPixelData()?;
    let (ox, oy) = ((sw - 41) / 2, (sh - 41) / 2);
    let boost = |v: u8| ((v as f32 - 128.0) * 1.2 + 132.0).clamp(14.0, 255.0) as u32;
    Ok((0..COVER_CELLS as u32)
        .map(|i| {
            let at = (((i / 41 + oy) * sw + i % 41 + ox) * 4) as usize;
            data.get(at..at + 3).map_or(0, |p| boost(p[2]) << 16 | boost(p[1]) << 8 | boost(p[0]))
        })
        .collect())
}

/// Lit le volume de Spotify dans le mélangeur, après l'avoir réglé si `set` est donné.
fn volume(set: Option<f32>) -> Option<f32> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let manager: IAudioSessionManager2 = devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?.Activate(CLSCTX_ALL, None).ok()?;
        let list = manager.GetSessionEnumerator().ok()?;
        let mut level = None;
        for i in 0..list.GetCount().ok()? {
            let Ok(control) = list.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
            if !control.GetProcessId().is_ok_and(|pid| process_name(pid).is_some_and(|n| is_spotify(&n))) {
                continue;
            }
            let Ok(simple) = control.cast::<ISimpleAudioVolume>() else { continue };
            if let Some(v) = set {
                _ = simple.SetMasterVolume(v, std::ptr::null());
            }
            level = simple.GetMasterVolume().ok().or(level);
        }
        level
    }
}

fn process_name(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        _ = CloseHandle(process);
        ok.ok()?;
        String::from_utf16_lossy(&buf[..len as usize]).rsplit('\\').next().map(str::to_owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut [u64; 9], size: u32) -> i32;
    }

    /// Retrouver Spotify cent fois ne doit rien laisser derrière. Demande Spotify ouvert.
    #[test]
    #[ignore]
    fn abonnements() {
        unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
        let manager = Manager::RequestAsync().and_then(|op| op.join()).unwrap();
        let (tx, rx) = channel();
        let mut link = None;
        for round in 0..12 {
            match round {
                0..6 => (0..100).for_each(|_| {
                    drop(link.take());
                    link = find(&manager).and_then(|s| Link::new(s, &tx));
                }),
                _ => (0..10).for_each(|_| _ = link.as_ref().and_then(|l: &Link| read(&l.session))),
            }
            let (mut handles, mut memory) = (0, [0u64; 9]);
            unsafe {
                _ = GetProcessHandleCount(GetCurrentProcess(), &mut handles);
                _ = K32GetProcessMemoryInfo(-1, &mut memory, 72);
            }
            println!("{} : {handles} handles, {} Ko, Spotify {}", if round < 6 { "100 abonnements" } else { "10 lectures" }, memory[7] / 1024, link.is_some());
        }
        // Avec de la musique en cours, Windows donne la position toutes les quelques secondes.
        let heard = |what: &str| {
            rx.try_iter().for_each(drop);
            std::thread::sleep(Duration::from_secs(10));
            println!("{what} : {} signaux", rx.try_iter().count());
        };
        heard("abonné");
        drop(link);
        heard("désabonné");
    }
}
