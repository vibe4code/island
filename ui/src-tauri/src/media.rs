//! "Now playing" from any app that talks to Windows' media controls
//! (Spotify, browsers/YouTube, VLC, …) plus play/pause/next/previous.

use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    /// App id, e.g. "Spotify.exe" or "MSEdge".
    pub app: String,
    pub playing: bool,
    pub can_next: bool,
    pub can_prev: bool,
    /// Cover art as data URL.
    pub cover: Option<String>,
}

fn session() -> Option<Session> {
    let mgr = Manager::RequestAsync().ok()?.join().ok()?;
    mgr.GetCurrentSession().ok()
}

fn cover(s: &Session) -> Option<String> {
    use base64::Engine;
    let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()? as u32;
    if size == 0 || size > 4_000_000 {
        return None;
    }
    let mime = stream
        .ContentType()
        .map(|m| m.to_string())
        .unwrap_or_else(|_| "image/png".into());
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    reader.LoadAsync(size).ok()?.join().ok()?;
    let mut buf = vec![0u8; size as usize];
    reader.ReadBytes(&mut buf).ok()?;
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(buf)
    ))
}

fn now(prev: Option<&NowPlaying>) -> Option<NowPlaying> {
    let s = session()?;
    let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let info = s.GetPlaybackInfo().ok()?;
    let controls = info.Controls().ok()?;
    let title = props.Title().ok()?.to_string();
    if title.is_empty() {
        return None;
    }
    let artist = props.Artist().map(|a| a.to_string()).unwrap_or_default();
    // Cover only changes with the track – don't re-read it every poll.
    let cover = match prev {
        Some(p) if p.title == title && p.artist == artist => p.cover.clone(),
        _ => cover(&s),
    };
    Some(NowPlaying {
        app: s
            .SourceAppUserModelId()
            .map(|a| a.to_string())
            .unwrap_or_default(),
        playing: info.PlaybackStatus().ok() == Some(Status::Playing),
        can_next: controls.IsNextEnabled().unwrap_or(false),
        can_prev: controls.IsPreviousEnabled().unwrap_or(false),
        title,
        artist,
        cover,
    })
}

pub fn control(action: &str) -> Result<(), String> {
    // SAFETY: joining the MTA on this thread is harmless if already joined.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let s = session().ok_or(crate::i18n::tr(
        "Keine Wiedergabe aktiv",
        "Nothing is playing",
    ))?;
    let op = match action {
        "toggle" => s.TryTogglePlayPauseAsync(),
        "next" => s.TrySkipNextAsync(),
        "prev" => s.TrySkipPreviousAsync(),
        _ => return Err(crate::i18n::tr("unbekannte Aktion", "unknown action").into()),
    };
    op.and_then(|o| o.join())
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("media".into())
        .spawn(move || {
            // SAFETY: this thread lives in the MTA for its whole life.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let mut last: Option<NowPlaying> = None;
            loop {
                let cur = now(last.as_ref());
                if cur != last {
                    let _ = app.emit("media://now", &cur);
                    last = cur;
                }
                std::thread::sleep(Duration::from_millis(1200));
            }
        })
        .expect("spawn media thread");
}
