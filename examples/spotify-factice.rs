//! Faux lecteur silencieux pour tester la carte musique sans Spotify.
//! Usage : spotify-factice <durée en s> <image>
use std::time::{Duration, Instant};
use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
use windows::Media::Core::MediaSource;
use windows::Media::Playback::MediaPlayer;
use windows::Media::{MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControlsButton as Button, SystemMediaTransportControlsTimelineProperties};
use windows::Storage::{StorageFile, Streams::RandomAccessStreamReference};
use windows::core::{HSTRING, Result};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let wav = std::env::temp_dir().join("spotify-factice.wav");
    let data = vec![128u8; 8000 * 200];
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend((36 + data.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    std::fs::write(&wav, out).unwrap();

    let player = MediaPlayer::new()?;
    player.CommandManager()?.SetIsEnabled(false)?;
    player.SetSource(&MediaSource::CreateFromUri(&Uri::CreateUri(&HSTRING::from(format!("file:///{}", wav.display()).replace('\\', "/")))?)?)?;
    let smtc = player.SystemMediaTransportControls()?;
    for set in [smtc.SetIsEnabled(true), smtc.SetIsPlayEnabled(true), smtc.SetIsPauseEnabled(true), smtc.SetIsNextEnabled(true), smtc.SetIsPreviousEnabled(true)] {
        set?;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    smtc.ButtonPressed(&TypedEventHandler::new(move |_, e: windows::core::Ref<windows::Media::SystemMediaTransportControlsButtonPressedEventArgs>| {
        _ = tx.send(e.ok()?.Button()?);
        Ok(())
    }))?;
    let show = |title: &str, artist: &str| -> Result<()> {
        let d = smtc.DisplayUpdater()?;
        d.SetType(MediaPlaybackType::Music)?;
        d.MusicProperties()?.SetTitle(&HSTRING::from(title))?;
        d.MusicProperties()?.SetArtist(&HSTRING::from(artist))?;
        d.SetThumbnail(&RandomAccessStreamReference::CreateFromFile(&StorageFile::GetFileFromPathAsync(&HSTRING::from(&args[2]))?.join()?)?)?;
        d.Update()
    };
    let timeline = |s: i64| -> Result<()> {
        let t = SystemMediaTransportControlsTimelineProperties::new()?;
        t.SetEndTime(TimeSpan { duration: 200 * 10_000_000 })?;
        t.SetMaxSeekTime(TimeSpan { duration: 200 * 10_000_000 })?;
        t.SetPosition(TimeSpan { duration: s * 10_000_000 })?;
        smtc.UpdateTimelineProperties(&t)
    };
    show("Premier morceau", "Artiste test")?;
    player.Play()?;
    smtc.SetPlaybackStatus(MediaPlaybackStatus::Playing)?;
    timeline(65)?;
    let end = Instant::now() + Duration::from_secs(args[1].parse().unwrap());
    while let Ok(button) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        println!("bouton {}", button.0);
        match button {
            Button::Pause => { player.Pause()?; smtc.SetPlaybackStatus(MediaPlaybackStatus::Paused)?; }
            Button::Play => { player.Play()?; smtc.SetPlaybackStatus(MediaPlaybackStatus::Playing)?; }
            Button::Next => { show("Deuxième morceau au titre bien trop long", "Artiste suivant")?; timeline(0)?; }
            _ => {}
        }
    }
    Ok(())
}
