//! Keyframes from a video, so Claude can "watch" a screen recording: the
//! decoder delivers NV12, scene changes are detected on a small grey
//! thumbnail of the Y plane (cheap), and only the chosen frames are
//! converted to RGB and saved as PNG.
//!
//! Expects COM + MFStartup on the calling thread.

use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::core::{Interface, HSTRING};
use windows::Win32::Media::MediaFoundation::*;
use xcap::image::{imageops, RgbImage};

/// At most this many frames go to Claude.
pub const MAX_FRAMES: usize = 12;
/// Only the first part of long videos is looked at.
const MAX_LEN: Duration = Duration::from_secs(15 * 60);
/// Look at two frames per second for scene changes.
const STEP: Duration = Duration::from_millis(500);
/// Even without a visible change, keep a frame at least this often.
const MAX_GAP: Duration = Duration::from_secs(20);
/// Mean grey difference (0–255) that counts as a new scene.
const SCENE: f64 = 6.0;
const THUMB: (usize, usize) = (64, 36);

pub struct Frame {
    pub at: Duration,
    pub path: PathBuf,
}

/// Grey thumbnail of a Y plane (box filter).
fn thumb(y: &[u8], pitch: usize, w: usize, h: usize) -> Vec<u8> {
    let (tw, th) = THUMB;
    let mut out = vec![0u8; tw * th];
    for ty in 0..th {
        for tx in 0..tw {
            let (x0, x1) = (tx * w / tw, ((tx + 1) * w / tw).max(tx * w / tw + 1));
            let (y0, y1) = (ty * h / th, ((ty + 1) * h / th).max(ty * h / th + 1));
            let mut sum = 0u64;
            let mut n = 0u64;
            // Sample a 4×4 grid inside the cell, plenty for change detection.
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = x0 + (x1 - x0) * sx / 4;
                    let py = y0 + (y1 - y0) * sy / 4;
                    sum += y[py * pitch + px] as u64;
                    n += 1;
                }
            }
            out[ty * tw + tx] = (sum / n) as u8;
        }
    }
    out
}

fn diff(a: &[u8], b: &[u8]) -> f64 {
    let s: u64 = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y) as u64).sum();
    s as f64 / a.len() as f64
}

/// NV12 (Y plane + interleaved UV) → RGB, BT.709 limited range.
fn nv12_to_rgb(buf: &[u8], pitch: usize, coded_h: usize, w: usize, h: usize) -> RgbImage {
    let uv = &buf[pitch * coded_h..];
    let mut img = RgbImage::new(w as u32, h as u32);
    for y in 0..h {
        for x in 0..w {
            let yy = buf[y * pitch + x] as f32 - 16.0;
            let i = (y / 2) * pitch + (x & !1);
            let u = uv[i] as f32 - 128.0;
            let v = uv[i + 1] as f32 - 128.0;
            let c = 1.164 * yy;
            let r = c + 1.793 * v;
            let g = c - 0.213 * u - 0.533 * v;
            let b = c + 2.112 * u;
            img.put_pixel(
                x as u32,
                y as u32,
                xcap::image::Rgb([
                    r.clamp(0.0, 255.0) as u8,
                    g.clamp(0.0, 255.0) as u8,
                    b.clamp(0.0, 255.0) as u8,
                ]),
            );
        }
    }
    img
}

/// Pick the frame times worth keeping from (time, is_scene_change) marks:
/// scene changes, plus one at least every `MAX_GAP`, thinned out evenly
/// to `MAX_FRAMES`.
pub fn choose(marks: &[(Duration, bool)]) -> Vec<usize> {
    let mut keep: Vec<usize> = Vec::new();
    let mut last: Option<Duration> = None;
    for (i, (t, scene)) in marks.iter().enumerate() {
        let gap = last.is_none_or(|l| *t >= l + MAX_GAP);
        if *scene || gap {
            keep.push(i);
            last = Some(*t);
        }
    }
    if keep.len() > MAX_FRAMES {
        let n = keep.len();
        keep = (0..MAX_FRAMES)
            .map(|k| keep[k * (n - 1) / (MAX_FRAMES - 1)])
            .collect();
    }
    keep
}

/// Decode `video` and write its keyframes as PNGs into `out_dir`.
pub fn extract(video: &Path, out_dir: &Path) -> Result<Vec<Frame>, String> {
    let e = |what: &'static str| move |err: windows::core::Error| format!("{what}: {err}");
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let first = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    // SAFETY: Media Foundation calls with valid, owned COM objects; buffer
    // pointers are only used while the buffer is locked.
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(video.as_os_str()), None)
            .map_err(e(crate::i18n::tr("Video öffnen", "Open video")))?;
        let t = MFCreateMediaType().map_err(e("MediaType"))?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(e("major"))?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
            .map_err(e("nv12"))?;
        reader
            .SetCurrentMediaType(first, None, &t)
            .map_err(e("Decoder"))?;
        let cur = reader.GetCurrentMediaType(first).map_err(e("Format"))?;
        let size = cur
            .GetUINT64(&MF_MT_FRAME_SIZE)
            .map_err(e(crate::i18n::tr("Größe", "Size")))?;
        let (coded_w, coded_h) = ((size >> 32) as usize, (size & 0xFFFF_FFFF) as usize);
        // Visible area (H.264 pads 1080 to 1088).
        let (w, h) = {
            let mut area = MFVideoArea::default();
            let ok = cur
                .GetBlob(
                    &MF_MT_MINIMUM_DISPLAY_APERTURE,
                    std::slice::from_raw_parts_mut(
                        &mut area as *mut MFVideoArea as *mut u8,
                        std::mem::size_of::<MFVideoArea>(),
                    ),
                    None,
                )
                .is_ok();
            if ok && area.Area.cx > 0 && area.Area.cy > 0 {
                (area.Area.cx as usize, area.Area.cy as usize)
            } else {
                (coded_w, coded_h)
            }
        };

        // Pass 1: grey thumbnails every STEP, keep NV12 copies of candidates.
        let mut marks: Vec<(Duration, bool)> = Vec::new();
        let mut candidates: Vec<Option<(Vec<u8>, usize, usize)>> = Vec::new();
        let mut prev_thumb: Option<Vec<u8>> = None;
        let mut next = Duration::ZERO;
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
                .map_err(e(crate::i18n::tr("Lesen", "Read")))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let at = Duration::from_nanos(ts.max(0) as u64 * 100);
            if at > MAX_LEN {
                break;
            }
            if at < next {
                continue;
            }
            next = at + STEP;
            let buf = sample
                .ConvertToContiguousBuffer()
                .map_err(e(crate::i18n::tr("Puffer", "Buffer")))?;
            let (data, pitch) = if let Ok(b2) = buf.cast::<IMF2DBuffer>() {
                let mut scan0 = std::ptr::null_mut();
                let mut pitch = 0i32;
                b2.Lock2D(&mut scan0, &mut pitch).map_err(e("Lock2D"))?;
                let pitch = pitch.unsigned_abs() as usize;
                let len = pitch * coded_h * 3 / 2;
                let v = std::slice::from_raw_parts(scan0, len).to_vec();
                let _ = b2.Unlock2D();
                (v, pitch)
            } else {
                let mut p = std::ptr::null_mut();
                let mut len = 0u32;
                buf.Lock(&mut p, None, Some(&mut len)).map_err(e("Lock"))?;
                let v = std::slice::from_raw_parts(p, len as usize).to_vec();
                let _ = buf.Unlock();
                (v, coded_w)
            };
            // Coded height as stored (some decoders align further).
            let rows = (data.len() * 2 / 3) / pitch.max(1);
            if rows < h || pitch < w {
                continue;
            }
            let th = thumb(&data, pitch, w, h);
            let scene = prev_thumb.as_ref().is_none_or(|p| diff(p, &th) > SCENE);
            if scene {
                prev_thumb = Some(th);
            }
            marks.push((at, scene));
            // Keep pixels only for frames that may be chosen (scene
            // changes) plus the latest frame (for the gap rule).
            candidates.push(Some((data, pitch, rows)));
            let keep = choose(&marks);
            for (i, c) in candidates.iter_mut().enumerate() {
                if c.is_some() && !keep.contains(&i) && i + 1 != marks.len() {
                    *c = None;
                }
            }
        }

        // Pass 2: write the chosen frames.
        let mut out = Vec::new();
        for i in choose(&marks) {
            let Some(Some((data, pitch, rows))) = candidates.get(i) else {
                continue;
            };
            let mut img = nv12_to_rgb(data, *pitch, *rows, w, h);
            if img.width() > 1600 {
                let nh = img.height() * 1600 / img.width();
                img = imageops::resize(&img, 1600, nh, imageops::FilterType::Triangle);
            }
            let at = marks[i].0;
            let path = out_dir.join(format!("bild-{:03}s.png", at.as_secs()));
            img.save(&path).map_err(|e| e.to_string())?;
            out.push(Frame { at, path });
        }
        if out.is_empty() {
            return Err(crate::i18n::tr(
                "Keine Bilder im Video gefunden",
                "No frames found in the video",
            )
            .into());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: u64) -> Duration {
        Duration::from_secs(x)
    }

    #[test]
    fn chooses_scene_changes_and_gaps() {
        // First frame, a change at 5 s, nothing until 30 s (gap rule at 25 s).
        let marks: Vec<(Duration, bool)> = (0..=30).map(|t| (s(t), t == 0 || t == 5)).collect();
        assert_eq!(choose(&marks), vec![0, 5, 25]);
    }

    #[test]
    fn thins_out_to_max() {
        let marks: Vec<(Duration, bool)> = (0..100).map(|t| (s(t), true)).collect();
        let k = choose(&marks);
        assert_eq!(k.len(), MAX_FRAMES);
        assert_eq!((k[0], *k.last().unwrap()), (0, 99));
    }

    #[test]
    fn thumb_and_diff() {
        let (w, h) = (128, 72);
        let black = vec![16u8; w * h];
        let mut white = black.clone();
        white.iter_mut().for_each(|p| *p = 235);
        let (a, b) = (thumb(&black, w, w, h), thumb(&white, w, w, h));
        assert_eq!(diff(&a, &a), 0.0);
        assert!(diff(&a, &b) > 200.0);
    }

    /// Records a short clip of the screen, then extracts frames from it.
    /// Manual: `cargo test -p island-ui frames -- --ignored`.
    #[test]
    #[ignore]
    fn extracts_from_real_recording() {
        use crate::recorder::{even, Encoder, GdiCapture, FPS};
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
        let dir = std::env::temp_dir().join("Island").join("frames-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        }
        let r = even(crate::snip::Rect {
            x: 0,
            y: 0,
            w: 1280,
            h: 720,
        });
        let video = dir.join("clip.mp4");
        {
            let mut enc = Encoder::new(&video, r.w as u32, r.h as u32, FPS).unwrap();
            let mut cap = GdiCapture::new(r).unwrap();
            let frame = Duration::from_secs(1) / FPS;
            for i in 0..FPS * 3 {
                enc.write(cap.grab(), frame * i, frame).unwrap();
            }
            enc.finish().unwrap();
        }
        let frames = extract(&video, &dir.join("bilder")).unwrap();
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
        assert!(!frames.is_empty());
        let img = xcap::image::open(&frames[0].path).unwrap();
        assert_eq!((img.width(), img.height()), (1280, 720));
        if std::env::var_os("ISLAND_KEEP").is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
