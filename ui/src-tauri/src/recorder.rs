//! Region screen recording → H.264 MP4, all with what Windows ships:
//! GDI `BitBlt` for capture (plus the mouse cursor drawn in) and the
//! Media Foundation sink writer for encoding (uses the GPU's hardware
//! encoder when available). No ffmpeg, no extra runtime.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use crate::snip::Rect;

pub const FPS: u32 = 30;

pub struct Recording {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<Result<PathBuf, String>>,
    pub started: Instant,
    pub region: Rect,
}

/// Result of a finished recording.
pub struct Done {
    pub path: PathBuf,
    pub duration: Duration,
}

impl Recording {
    pub fn stop(self) -> Result<Done, String> {
        self.stop.store(true, Ordering::Relaxed);
        let duration = self.started.elapsed();
        let path = self
            .handle
            .join()
            .map_err(|_| crate::i18n::tr("Aufnahme-Thread abgestürzt", "Recording thread crashed").to_string())??;
        Ok(Done { path, duration })
    }
}

/// H.264 needs even dimensions; keep it within the requested region.
pub fn even(r: Rect) -> Rect {
    Rect {
        w: r.w & !1,
        h: r.h & !1,
        ..r
    }
}

pub fn start(region: Rect) -> Result<Recording, String> {
    let region = even(region);
    if region.w < 32 || region.h < 32 {
        return Err(crate::i18n::tr("Bereich zu klein für ein Video (mind. 32×32)", "Area too small for a video (min. 32×32)").into());
    }
    let path = output_path()?;
    let stop = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let s = stop.clone();
    let p = path.clone();
    let handle = std::thread::Builder::new()
        .name("recorder".into())
        .spawn(move || record_loop(region, &p, &s, ready_tx).map(|_| p))
        .map_err(|e| e.to_string())?;
    // Surface setup errors (encoder missing, path not writable) right away.
    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(())) => Ok(Recording {
            stop,
            handle,
            started: Instant::now(),
            region,
        }),
        Ok(Err(e)) => Err(e),
        Err(_) => {
            stop.store(true, Ordering::Relaxed);
            Err(crate::i18n::tr("Encoder startet nicht", "Encoder won't start").into())
        }
    }
}

fn record_loop(
    r: Rect,
    path: &Path,
    stop: &AtomicBool,
    ready: std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    // SAFETY: COM/MF init and shutdown are paired on this thread.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|e| e.to_string())?;
    }
    let result = (|| {
        let setup = Encoder::new(path, r.w as u32, r.h as u32, FPS)
            .and_then(|enc| GdiCapture::new(r).map(|cap| (enc, cap)));
        let (mut enc, mut cap) = match setup {
            Ok(v) => {
                let _ = ready.send(Ok(()));
                v
            }
            Err(e) => {
                let _ = ready.send(Err(e.clone()));
                return Err(e);
            }
        };
        let t0 = Instant::now();
        let frame = Duration::from_secs(1) / FPS;
        let mut n: u32 = 0;
        while !stop.load(Ordering::Relaxed) {
            let due = t0 + frame * n;
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
            let bits = cap.grab();
            enc.write(bits, frame * n, frame)?;
            n += 1;
            // Fell behind (slow machine): skip frames instead of drifting.
            let behind = t0.elapsed().as_nanos() / frame.as_nanos();
            if behind > n as u128 + 2 {
                n = behind as u32;
            }
        }
        enc.finish()
    })();
    // SAFETY: matches the startup above.
    unsafe {
        let _ = MFShutdown();
        CoUninitialize();
    }
    result
}

/// `%USERPROFILE%\Videos\Island\Island-YYYYMMDD-HHMMSS.mp4`
fn output_path() -> Result<PathBuf, String> {
    output_path_named("Island")
}

/// `%USERPROFILE%\Videos\Island\<prefix>-YYYYMMDD-HHMMSS.mp4`
pub fn output_path_named(prefix: &str) -> Result<PathBuf, String> {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let base = std::env::var_os("USERPROFILE").ok_or(crate::i18n::tr("kein Benutzerordner", "no user folder"))?;
    let dir = PathBuf::from(base).join("Videos").join("Island");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // SAFETY: plain FFI query.
    let t = unsafe { GetLocalTime() };
    Ok(dir.join(format!(
        "{prefix}-{:04}{:02}{:02}-{:02}{:02}{:02}.mp4",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )))
}

// ---------------------------------------------------------------------------
// Capture

pub struct GdiCapture {
    r: Rect,
    screen: windows::Win32::Graphics::Gdi::HDC,
    mem: windows::Win32::Graphics::Gdi::HDC,
    bmp: windows::Win32::Graphics::Gdi::HBITMAP,
    old: windows::Win32::Graphics::Gdi::HGDIOBJ,
    bits: *mut u8,
    len: usize,
}

impl GdiCapture {
    pub fn new(r: Rect) -> Result<Self, String> {
        use windows::Win32::Graphics::Gdi::*;
        // SAFETY: standard GDI setup; every object is released in Drop.
        unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(Some(screen));
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: r.w,
                    // Positive height = bottom-up rows, which is exactly what
                    // Media Foundation's RGB32 default stride expects.
                    biHeight: r.h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| format!("CreateDIBSection: {e}"))?;
            let old = SelectObject(mem, bmp.into());
            Ok(Self {
                r,
                screen,
                mem,
                bmp,
                old,
                bits: bits as *mut u8,
                len: (r.w * r.h * 4) as usize,
            })
        }
    }

    /// One frame (bottom-up BGRA) including the mouse cursor.
    pub fn grab(&mut self) -> &[u8] {
        use windows::Win32::Graphics::Gdi::{BitBlt, DeleteObject, CAPTUREBLT, SRCCOPY};
        use windows::Win32::UI::WindowsAndMessaging::{
            DrawIconEx, GetCursorInfo, GetIconInfo, CURSORINFO, CURSOR_SHOWING, DI_NORMAL, ICONINFO,
        };
        let r = self.r;
        // SAFETY: DCs/bitmap are valid for the lifetime of self.
        unsafe {
            let _ = BitBlt(
                self.mem,
                0,
                0,
                r.w,
                r.h,
                Some(self.screen),
                r.x,
                r.y,
                SRCCOPY | CAPTUREBLT,
            );
            let mut ci = CURSORINFO {
                cbSize: std::mem::size_of::<CURSORINFO>() as u32,
                ..Default::default()
            };
            if GetCursorInfo(&mut ci).is_ok() && ci.flags.0 & CURSOR_SHOWING.0 != 0 {
                let mut ii = ICONINFO::default();
                if GetIconInfo(ci.hCursor.into(), &mut ii).is_ok() {
                    let _ = DrawIconEx(
                        self.mem,
                        ci.ptScreenPos.x - r.x - ii.xHotspot as i32,
                        ci.ptScreenPos.y - r.y - ii.yHotspot as i32,
                        ci.hCursor.into(),
                        0,
                        0,
                        0,
                        None,
                        DI_NORMAL,
                    );
                    if !ii.hbmMask.is_invalid() {
                        let _ = DeleteObject(ii.hbmMask.into());
                    }
                    if !ii.hbmColor.is_invalid() {
                        let _ = DeleteObject(ii.hbmColor.into());
                    }
                }
            }
            std::slice::from_raw_parts(self.bits, self.len)
        }
    }
}

impl Drop for GdiCapture {
    fn drop(&mut self) {
        use windows::Win32::Graphics::Gdi::{DeleteDC, DeleteObject, ReleaseDC, SelectObject};
        // SAFETY: releasing exactly what `new` created.
        unsafe {
            SelectObject(self.mem, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.mem);
            ReleaseDC(None, self.screen);
        }
    }
}

// ---------------------------------------------------------------------------
// Encoding

pub struct Encoder {
    writer: IMFSinkWriter,
    stream: u32,
    frame_len: usize,
}

impl Encoder {
    /// Expects COM + MFStartup on the calling thread.
    pub fn new(path: &Path, w: u32, h: u32, fps: u32) -> Result<Self, String> {
        // SAFETY: Media Foundation calls with valid, owned COM objects.
        unsafe {
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 2).map_err(e("MFCreateAttributes"))?;
            let attrs = attrs.ok_or(crate::i18n::tr("keine Attribute", "no attributes"))?;
            attrs
                .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
                .map_err(e("HW"))?;
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attrs)
                .map_err(e("SinkWriter"))?;

            let size = ((w as u64) << 32) | h as u64;
            let rate = ((fps as u64) << 32) | 1;
            let par = (1u64 << 32) | 1;
            // ~0.12 bit per pixel and frame: crisp text, sane file size.
            let bitrate =
                ((w as f64 * h as f64 * fps as f64 * 0.12) as u32).clamp(2_000_000, 40_000_000);

            let out = MFCreateMediaType().map_err(e("MediaType"))?;
            out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(e("major"))?;
            out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(e("h264"))?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)
                .map_err(e("bitrate"))?;
            out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(e("interlace"))?;
            out.SetUINT64(&MF_MT_FRAME_SIZE, size).map_err(e("size"))?;
            out.SetUINT64(&MF_MT_FRAME_RATE, rate).map_err(e("rate"))?;
            out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, par)
                .map_err(e("par"))?;
            let stream = writer.AddStream(&out).map_err(e("AddStream"))?;

            let inp = MFCreateMediaType().map_err(e("MediaType"))?;
            inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(e("major"))?;
            inp.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(e("rgb32"))?;
            inp.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(e("interlace"))?;
            inp.SetUINT64(&MF_MT_FRAME_SIZE, size).map_err(e("size"))?;
            inp.SetUINT64(&MF_MT_FRAME_RATE, rate).map_err(e("rate"))?;
            inp.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, par)
                .map_err(e("par"))?;
            writer
                .SetInputMediaType(stream, &inp, None)
                .map_err(e(crate::i18n::tr("Eingabeformat", "input format")))?;
            writer.BeginWriting().map_err(e("BeginWriting"))?;
            Ok(Self {
                writer,
                stream,
                frame_len: (w * h * 4) as usize,
            })
        }
    }

    /// `bgra` must be bottom-up rows of exactly w×h×4 bytes.
    pub fn write(&mut self, bgra: &[u8], at: Duration, dur: Duration) -> Result<(), String> {
        if bgra.len() != self.frame_len {
            return Err(crate::i18n::tr("falsche Framegröße", "wrong frame size").into());
        }
        // SAFETY: buffer is locked while copying exactly its length.
        unsafe {
            let buf = MFCreateMemoryBuffer(self.frame_len as u32).map_err(e("Buffer"))?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None).map_err(e("Lock"))?;
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), p, self.frame_len);
            buf.Unlock().map_err(e("Unlock"))?;
            buf.SetCurrentLength(self.frame_len as u32)
                .map_err(e("Length"))?;
            let sample = MFCreateSample().map_err(e("Sample"))?;
            sample.AddBuffer(&buf).map_err(e("AddBuffer"))?;
            sample
                .SetSampleTime((at.as_nanos() / 100) as i64)
                .map_err(e("Time"))?;
            sample
                .SetSampleDuration((dur.as_nanos() / 100) as i64)
                .map_err(e("Duration"))?;
            self.writer
                .WriteSample(self.stream, &sample)
                .map_err(e("WriteSample"))
        }
    }

    pub fn finish(self) -> Result<(), String> {
        // SAFETY: finalizes the file; writer is dropped afterwards.
        unsafe { self.writer.Finalize() }.map_err(|e| format!("Finalize: {e}"))
    }
}

// ---------------------------------------------------------------------------
// Clipboard: a file list (CF_HDROP) – paste into Explorer, chats, mail …

pub fn copy_file_to_clipboard(path: &Path) -> Result<(), String> {
    copy_files_to_clipboard(&[path.to_path_buf()])
}

/// Several files as one CF_HDROP list.
pub fn copy_files_to_clipboard(paths: &[std::path::PathBuf]) -> Result<(), String> {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL, POINT};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_HDROP;
    use windows::Win32::UI::Shell::DROPFILES;

    let mut wide: Vec<u16> = Vec::new();
    for p in paths {
        wide.extend(p.as_os_str().to_string_lossy().encode_utf16());
        wide.push(0);
    }
    wide.push(0);
    let header = std::mem::size_of::<DROPFILES>();
    let size = header + wide.len() * 2;
    // SAFETY: the global block is sized for header + list; ownership passes
    // to the clipboard on success.
    unsafe {
        OpenClipboard(None).map_err(|e| crate::trf!("Zwischenablage: {e}", "Clipboard: {e}"))?;
        let result = (|| {
            EmptyClipboard().map_err(|e| e.to_string())?;
            let mem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, size).map_err(|e| e.to_string())?;
            let p = GlobalLock(mem) as *mut u8;
            if p.is_null() {
                return Err("GlobalLock".to_string());
            }
            let df = DROPFILES {
                pFiles: header as u32,
                pt: POINT::default(),
                fNC: false.into(),
                fWide: true.into(),
            };
            std::ptr::write_unaligned(p as *mut DROPFILES, df);
            std::ptr::copy_nonoverlapping(
                wide.as_ptr() as *const u8,
                p.add(header),
                wide.len() * 2,
            );
            let _ = GlobalUnlock(mem);
            SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(mem.0)))
                .map(|_| ())
                .map_err(|e| e.to_string())
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Map a Media Foundation error to a readable message.
fn e(what: &'static str) -> impl Fn(windows::core::Error) -> String {
    move |err| format!("{what}: {err}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Full pipeline: real screen capture (GDI + cursor) → H.264 MP4.
    #[test]
    fn records_screen_region() {
        let path = std::env::temp_dir().join("island-record-test.mp4");
        let _ = std::fs::remove_file(&path);
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let (s, p) = (stop.clone(), path.clone());
        let t = std::thread::spawn(move || {
            record_loop(
                Rect {
                    x: 0,
                    y: 0,
                    w: 320,
                    h: 240,
                },
                &p,
                &s,
                tx,
            )
        });
        rx.recv_timeout(Duration::from_secs(5))
            .unwrap()
            .expect("setup");
        std::thread::sleep(Duration::from_millis(700));
        stop.store(true, Ordering::Relaxed);
        t.join().unwrap().expect("recording");
        let len = std::fs::metadata(&path).unwrap().len();
        assert!(len > 1000, "mp4 too small: {len} bytes");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn even_dims() {
        let r = even(Rect {
            x: 3,
            y: 4,
            w: 101,
            h: 57,
        });
        assert_eq!((r.x, r.y, r.w, r.h), (3, 4, 100, 56));
    }

    /// Encodes one second of synthetic frames through the real Media
    /// Foundation pipeline – proves the H.264 path works on this machine.
    #[test]
    fn encodes_mp4() {
        let path = std::env::temp_dir().join("island-encoder-test.mp4");
        let _ = std::fs::remove_file(&path);
        let (w, h) = (320u32, 240u32);
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        }
        let mut enc = Encoder::new(&path, w, h, FPS).expect("encoder");
        let frame = Duration::from_secs(1) / FPS;
        let mut buf = vec![0u8; (w * h * 4) as usize];
        for i in 0..FPS {
            for (j, px) in buf.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let x = (j as u32 % w + i * 8) as u8;
                px.copy_from_slice(&[x, (j / w as usize) as u8, 128, 255]);
            }
            enc.write(&buf, frame * i, frame).expect("write");
        }
        enc.finish().expect("finish");
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
        let len = std::fs::metadata(&path).unwrap().len();
        assert!(len > 1000, "mp4 too small: {len} bytes");
        let _ = std::fs::remove_file(&path);
    }
}
