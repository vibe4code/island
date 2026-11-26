//! Sofort-Wiederholung (instant replay): while switched on, the primary
//! screen is recorded continuously into short MP4 pieces in %TEMP%. Only
//! as many pieces are kept as the chosen length needs; older ones are
//! deleted right away. The hotkey joins the newest pieces – without
//! re-encoding, the H.264 samples are copied over – into
//! `Videos\Island\Replay-….mp4` and puts it on the clipboard.
//!
//! Opt-in (setting `replay_aktiv`, default off): continuous capture costs
//! a little CPU/GPU. Exclusive-fullscreen games may come out black (GDI).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter};
use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use crate::recorder::{self, Encoder, GdiCapture, FPS};
use crate::settings;
use crate::snip::Rect;

/// Length of one piece. The saved clip is between N and N + SEGMENT long.
const SEGMENT: Duration = Duration::from_secs(10);

enum Cmd {
    Save,
    Stop,
}

static CTRL: Mutex<Option<Sender<Cmd>>> = Mutex::new(None);

/// Start or stop the background recorder to match the setting.
pub fn apply(app: &AppHandle) {
    let on = settings::get_bool("replay_aktiv");
    let mut ctrl = CTRL.lock().unwrap_or_else(|p| p.into_inner());
    if on && ctrl.is_none() {
        let (tx, rx) = channel();
        let app = app.clone();
        let spawned = std::thread::Builder::new()
            .name("replay".into())
            .spawn(move || {
                if let Err(e) = run(&app, rx) {
                    tracing::warn!("Sofort-Wiederholung: {e}");
                    toast(&app, crate::trf!("Sofort-Wiederholung: {e}", "Instant replay: {e}"), false);
                }
                // Whatever ended the loop: mark it as stopped.
                CTRL.lock().unwrap_or_else(|p| p.into_inner()).take();
            });
        if spawned.is_ok() {
            *ctrl = Some(tx);
        }
    } else if !on {
        if let Some(tx) = ctrl.take() {
            let _ = tx.send(Cmd::Stop);
        }
    }
}

/// Hotkey: save the last seconds.
pub fn save(app: &AppHandle) {
    let ctrl = CTRL.lock().unwrap_or_else(|p| p.into_inner());
    match ctrl.as_ref() {
        Some(tx) if tx.send(Cmd::Save).is_ok() => {}
        _ => toast(
            app,
            crate::i18n::tr(
                "Sofort-Wiederholung ist aus – in den Einstellungen einschalten",
                "Instant replay is off – turn it on in Settings",
            ),
            false,
        ),
    }
}

fn toast(app: &AppHandle, text: impl Into<String>, ok: bool) {
    let _ = app.emit(
        "island://toast",
        serde_json::json!({ "text": text.into(), "ok": ok }),
    );
}

fn seconds() -> Duration {
    Duration::from_secs(settings::get_f64("replay_sekunden").clamp(5.0, 300.0) as u64)
}

fn temp_dir() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("Island").join("replay");
    // Leftovers from a crash: they are only temporary pieces.
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn primary_screen() -> Rect {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    // SAFETY: plain metric queries.
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    recorder::even(Rect { x: 0, y: 0, w, h })
}

/// The piece currently being written.
struct Piece {
    enc: Encoder,
    path: PathBuf,
    t0: Instant,
    n: u32,
}

impl Piece {
    fn start(dir: &Path, count: &mut u64, r: Rect) -> Result<Self, String> {
        *count += 1;
        let path = dir.join(format!("piece-{count:06}.mp4"));
        Ok(Self {
            enc: Encoder::new(&path, r.w as u32, r.h as u32, FPS)?,
            path,
            t0: Instant::now(),
            n: 0,
        })
    }

    fn finish(self) -> (PathBuf, Duration) {
        let len = self.t0.elapsed();
        if let Err(e) = self.enc.finish() {
            tracing::warn!("Replay-Stück: {e}");
        }
        (self.path, len)
    }
}

fn run(app: &AppHandle, rx: Receiver<Cmd>) -> Result<(), String> {
    let dir = temp_dir()?;
    // SAFETY: COM/MF init and shutdown are paired on this thread.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|e| e.to_string())?;
    }
    let result = record(app, &rx, &dir);
    // SAFETY: matches the startup above.
    unsafe {
        let _ = MFShutdown();
        CoUninitialize();
    }
    // Pieces not handed to a save are deleted.
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name();
            if name.to_string_lossy().starts_with("piece-") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    result
}

fn record(app: &AppHandle, rx: &Receiver<Cmd>, dir: &Path) -> Result<(), String> {
    let r = primary_screen();
    let mut cap = GdiCapture::new(r)?;
    let mut count = 0u64;
    let mut done: VecDeque<(PathBuf, Duration)> = VecDeque::new();
    let mut piece = Piece::start(dir, &mut count, r)?;
    let frame = Duration::from_secs(1) / FPS;
    toast(app, crate::i18n::tr("Sofort-Wiederholung läuft", "Instant replay is running"), true);

    loop {
        match rx.try_recv() {
            Ok(Cmd::Stop) | Err(TryRecvError::Disconnected) => break,
            Ok(Cmd::Save) => {
                done.push_back(piece.finish());
                let want = seconds();
                let pieces = newest_covering(&mut done, want);
                // The rest is older than needed.
                for (p, _) in done.drain(..) {
                    let _ = std::fs::remove_file(p);
                }
                let app = app.clone();
                std::thread::spawn(move || save_clip(&app, pieces, want));
                piece = Piece::start(dir, &mut count, r)?;
                continue;
            }
            Err(TryRecvError::Empty) => {}
        }

        let due = piece.t0 + frame * piece.n;
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        piece.enc.write(cap.grab(), frame * piece.n, frame)?;
        piece.n += 1;
        // Fell behind: skip frames instead of drifting.
        let behind = (piece.t0.elapsed().as_nanos() / frame.as_nanos()) as u32;
        if behind > piece.n + 2 {
            piece.n = behind;
        }

        if piece.t0.elapsed() >= SEGMENT {
            done.push_back(piece.finish());
            // Keep just enough finished pieces to cover the wanted length
            // together with the one being written.
            let keep = seconds().as_secs().div_ceil(SEGMENT.as_secs()) as usize;
            while done.len() > keep {
                if let Some((p, _)) = done.pop_front() {
                    let _ = std::fs::remove_file(p);
                }
            }
            piece = Piece::start(dir, &mut count, r)?;
        }
    }
    let (p, _) = piece.finish();
    let _ = std::fs::remove_file(p);
    Ok(())
}

/// Take the newest pieces (oldest first) that together last at least `want`.
fn newest_covering(done: &mut VecDeque<(PathBuf, Duration)>, want: Duration) -> Vec<PathBuf> {
    let mut total = Duration::ZERO;
    let mut out = Vec::new();
    while total < want {
        let Some((p, len)) = done.pop_back() else {
            break;
        };
        total += len;
        out.push(p);
    }
    out.reverse();
    out
}

fn save_clip(app: &AppHandle, pieces: Vec<PathBuf>, want: Duration) {
    let result = (|| {
        let out = recorder::output_path_named("Replay")?;
        // SAFETY: COM/MF init and shutdown are paired on this thread.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(|e| e.to_string())?;
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|e| e.to_string())?;
        }
        let joined = concat(&pieces, &out);
        // SAFETY: matches the startup above.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
        joined?;
        recorder::copy_file_to_clipboard(&out)?;
        Ok::<_, String>(out)
    })();
    for p in &pieces {
        let _ = std::fs::remove_file(p);
    }
    match result {
        Ok(out) => {
            toast(
                app,
                crate::trf!(
                    "Letzte {} s gespeichert · in der Zwischenablage",
                    "Last {} s saved · on the clipboard",
                    want.as_secs()
                ),
                true,
            );
            crate::captures::saved_video(app, &out);
        }
        Err(e) => toast(app, crate::trf!("Wiederholung nicht gespeichert: {e}", "Replay not saved: {e}"), false),
    }
}

/// Join MP4 pieces by copying their compressed samples (no re-encode).
/// Expects COM + MFStartup on the calling thread.
fn concat(files: &[PathBuf], out: &Path) -> Result<(), String> {
    let e = |what: &'static str| move |err: windows::core::Error| format!("{what}: {err}");
    let first = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    // SAFETY: Media Foundation calls with valid, owned COM objects.
    unsafe {
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(out.as_os_str()), None, None)
            .map_err(e("SinkWriter"))?;
        let mut stream: Option<u32> = None;
        let mut offset: i64 = 0;
        for f in files {
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(f.as_os_str()), None)
                .map_err(e("SourceReader"))?;
            let s = match stream {
                Some(s) => s,
                None => {
                    let t = reader.GetNativeMediaType(first, 0).map_err(e("Format"))?;
                    let s = writer.AddStream(&t).map_err(e("AddStream"))?;
                    writer
                        .SetInputMediaType(s, &t, None)
                        .map_err(e(crate::i18n::tr("Eingabeformat", "input format")))?;
                    writer.BeginWriting().map_err(e("BeginWriting"))?;
                    stream = Some(s);
                    s
                }
            };
            let mut end: i64 = 0;
            loop {
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample: Option<IMFSample> = None;
                reader
                    .ReadSample(
                        first,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut ts),
                        Some(&mut sample),
                    )
                    .map_err(e("ReadSample"))?;
                if let Some(smp) = sample {
                    let dur = smp.GetSampleDuration().unwrap_or(0);
                    end = end.max(ts + dur);
                    smp.SetSampleTime(ts + offset).map_err(e(crate::i18n::tr("Zeit", "time")))?;
                    writer.WriteSample(s, &smp).map_err(e("WriteSample"))?;
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
            }
            offset += end;
        }
        if stream.is_none() {
            return Err(crate::i18n::tr("nichts aufgenommen", "nothing recorded").into());
        }
        writer.Finalize().map_err(e("Finalize"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_newest_pieces_covering_length() {
        let mut d: VecDeque<(PathBuf, Duration)> = (1..=4)
            .map(|i| (PathBuf::from(format!("p{i}")), Duration::from_secs(10)))
            .collect();
        d.push_back((PathBuf::from("p5"), Duration::from_secs(4)));
        let got = newest_covering(&mut d, Duration::from_secs(20));
        assert_eq!(
            got,
            vec![
                PathBuf::from("p3"),
                PathBuf::from("p4"),
                PathBuf::from("p5")
            ]
        );
        assert_eq!(d.len(), 2, "older pieces stay for deletion");
    }

    /// Records two short pieces of the real screen and joins them.
    /// Manual: `cargo test -p island-ui replay -- --ignored`.
    #[test]
    #[ignore]
    fn records_and_joins_pieces() {
        let dir = std::env::temp_dir().join("Island").join("replay-test");
        std::fs::create_dir_all(&dir).unwrap();
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        }
        let r = recorder::even(Rect {
            x: 0,
            y: 0,
            w: 640,
            h: 360,
        });
        let mut cap = GdiCapture::new(r).unwrap();
        let frame = Duration::from_secs(1) / FPS;
        let mut count = 0;
        let mut pieces = Vec::new();
        for _ in 0..2 {
            let mut p = Piece::start(&dir, &mut count, r).unwrap();
            for i in 0..FPS {
                p.enc.write(cap.grab(), frame * i, frame).unwrap();
            }
            pieces.push(p.finish().0);
        }
        let out = dir.join("joined.mp4");
        let _ = std::fs::remove_file(&out);
        concat(&pieces, &out).unwrap();
        // Read back: ~2 s of video.
        let len = unsafe {
            let reader =
                MFCreateSourceReaderFromURL(&HSTRING::from(out.as_os_str()), None).unwrap();
            let first = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let mut frames = 0;
            loop {
                let mut flags = 0u32;
                let mut s: Option<IMFSample> = None;
                reader
                    .ReadSample(first, 0, None, Some(&mut flags), None, Some(&mut s))
                    .unwrap();
                if s.is_some() {
                    frames += 1;
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
            }
            frames
        };
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
        assert!(len >= 2 * FPS - 2, "joined clip has {len} frames");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
