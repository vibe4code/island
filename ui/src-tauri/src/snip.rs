//! Island's own snipping: freeze all monitors, show a selection overlay per
//! monitor (rectangle / window / freeform / full screen), then either copy the
//! cut-out to the clipboard or start a region recording.
//!
//! Flow: `start` captures every monitor and opens one overlay window
//! (`snip-<i>`) per monitor. Each overlay loads its frozen frame from the
//! custom protocol `snip://frame/<i>` (uncompressed BMP – no encode cost),
//! asks for its metadata via `info`, and reports the result via `finish`.

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder,
};
use xcap::image::RgbaImage;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// Pick a whole monitor with one click (multi-monitor "Bildschirm").
    Monitor,
    /// Recognize the text in the selection (OCR) and copy it.
    Text,
    /// Pick one pixel and copy its color as #RRGGBB.
    Color,
    /// Read a QR code in the selection.
    Qr,
    Image,
    Video,
}

/// Physical-pixel rectangle.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    fn intersect(self, o: Rect) -> Option<Rect> {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        (x1 > x0 && y1 > y0).then_some(Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        })
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct WinInfo {
    /// Relative to the monitor, physical px.
    pub rect: Rect,
    pub title: String,
}

struct MonFrame {
    /// Monitor bounds on the virtual desktop.
    bounds: Rect,
    img: RgbaImage,
    bmp: Arc<Vec<u8>>,
}

struct Session {
    purpose: Purpose,
    frames: Vec<MonFrame>,
    /// Absolute, top-most first.
    windows: Vec<(Rect, String)>,
}

#[derive(Default)]
pub struct Snip {
    session: Mutex<Option<Session>>,
}

#[derive(Serialize)]
pub struct Info {
    pub purpose: Purpose,
    pub width: u32,
    pub height: u32,
    pub windows: Vec<WinInfo>,
}

impl Snip {
    /// Freeze all monitors and open the overlays.
    pub fn start(&self, app: &AppHandle, purpose: Purpose) -> Result<(), String> {
        {
            let mut s = self.session.lock().map_err(|e| e.to_string())?;
            if s.is_some() {
                return Ok(()); // already selecting
            }
            let monitors = xcap::Monitor::all().map_err(|e| e.to_string())?;
            let mut frames = Vec::new();
            for m in monitors {
                let bounds = Rect {
                    x: m.x().unwrap_or(0),
                    y: m.y().unwrap_or(0),
                    w: m.width().unwrap_or(0) as i32,
                    h: m.height().unwrap_or(0) as i32,
                };
                let img = m.capture_image().map_err(|e| crate::trf!("Aufnahme: {e}", "Capture: {e}"))?;
                let bmp = Arc::new(encode_bmp(&img));
                frames.push(MonFrame { bounds, img, bmp });
            }
            *s = Some(Session {
                purpose,
                windows: windows_list(),
                frames,
            });
        }

        let n = self
            .session
            .lock()
            .map(|s| s.as_ref().map_or(0, |s| s.frames.len()))
            .unwrap_or(0);
        for i in 0..n {
            let bounds = self.bounds(i).ok_or(crate::i18n::tr("Monitor fehlt", "Monitor missing"))?;
            let win = WebviewWindowBuilder::new(
                app,
                format!("snip-{i}"),
                WebviewUrl::App("index.html".into()),
            )
            .title(crate::i18n::tr("Island Auswahl", "Island selection"))
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .shadow(false)
            .visible(false)
            .build()
            .map_err(|e| e.to_string())?;
            let _ = win.set_position(PhysicalPosition::new(bounds.x, bounds.y));
            let _ = win.set_size(PhysicalSize::new(bounds.w as u32, bounds.h as u32));
        }
        Ok(())
    }

    fn bounds(&self, i: usize) -> Option<Rect> {
        let s = self.session.lock().ok()?;
        s.as_ref()?.frames.get(i).map(|f| f.bounds)
    }

    pub fn info(&self, mon: usize) -> Result<Info, String> {
        let s = self.session.lock().map_err(|e| e.to_string())?;
        let s = s.as_ref().ok_or(crate::i18n::tr("keine Auswahl aktiv", "no selection active"))?;
        let f = s.frames.get(mon).ok_or(crate::i18n::tr("Monitor fehlt", "Monitor missing"))?;
        let windows = s
            .windows
            .iter()
            .filter_map(|(r, t)| {
                r.intersect(f.bounds).map(|c| WinInfo {
                    rect: Rect {
                        x: c.x - f.bounds.x,
                        y: c.y - f.bounds.y,
                        ..c
                    },
                    title: t.clone(),
                })
            })
            .collect();
        Ok(Info {
            purpose: s.purpose,
            width: f.img.width(),
            height: f.img.height(),
            windows,
        })
    }

    pub fn frame_bmp(&self, mon: usize) -> Option<Arc<Vec<u8>>> {
        let s = self.session.lock().ok()?;
        s.as_ref()?.frames.get(mon).map(|f| f.bmp.clone())
    }

    pub fn cancel(&self, app: &AppHandle) {
        if let Ok(mut s) = self.session.lock() {
            *s = None;
        }
        close_overlays(app);
    }

    /// Finish the selection. Returns what was done, for the island's toast.
    pub fn finish(
        &self,
        app: &AppHandle,
        mon: usize,
        rect: Rect,
        lasso: Option<Vec<(f64, f64)>>,
    ) -> Result<Finished, String> {
        let session = self
            .session
            .lock()
            .map_err(|e| e.to_string())?
            .take()
            .ok_or(crate::i18n::tr("keine Auswahl aktiv", "no selection active"))?;
        close_overlays(app);
        let frame = session.frames.get(mon).ok_or(crate::i18n::tr("Monitor fehlt", "Monitor missing"))?;
        let full = Rect {
            x: 0,
            y: 0,
            w: frame.img.width() as i32,
            h: frame.img.height() as i32,
        };
        let r = rect.intersect(full).ok_or(crate::i18n::tr("leere Auswahl", "empty selection"))?;

        match session.purpose {
            Purpose::Color => {
                let p = frame.img.get_pixel(r.x as u32, r.y as u32).0;
                let hex = format!("#{:02X}{:02X}{:02X}", p[0], p[1], p[2]);
                copy_text(&hex)?;
                Ok(Finished::Color(hex))
            }
            Purpose::Image | Purpose::Monitor | Purpose::Text | Purpose::Qr => {
                let mut img = xcap::image::imageops::crop_imm(
                    &frame.img, r.x as u32, r.y as u32, r.w as u32, r.h as u32,
                )
                .to_image();
                if let Some(poly) = lasso.filter(|p| p.len() >= 3) {
                    let local: Vec<(f64, f64)> = poly
                        .iter()
                        .map(|(x, y)| (x - r.x as f64, y - r.y as f64))
                        .collect();
                    apply_lasso(&mut img, &local);
                }
                if session.purpose == Purpose::Qr {
                    let codes = crate::qr::decode(&img);
                    let first = codes.first().ok_or(crate::i18n::tr("Kein QR-Code erkannt", "No QR code found"))?.clone();
                    copy_text(&first)?;
                    return Ok(Finished::Qr(first));
                }
                if session.purpose == Purpose::Text {
                    let r = crate::ocr::recognize(&img)?;
                    if r.text.is_empty() {
                        return Err(crate::i18n::tr("Kein Text erkannt", "No text found").into());
                    }
                    copy_text(&r.text)?;
                    return Ok(Finished::Text {
                        lines: r.lines,
                        chars: r.text.chars().count(),
                    });
                }
                copy_image(&img)?;
                crate::captures::save_image(app, img);
                Ok(Finished::Copied {
                    width: r.w as u32,
                    height: r.h as u32,
                })
            }
            Purpose::Video => Ok(Finished::Record(Rect {
                x: frame.bounds.x + r.x,
                y: frame.bounds.y + r.y,
                ..r
            })),
        }
    }
}

pub enum Finished {
    /// Decoded QR code content (already on the clipboard).
    Qr(String),
    /// `#RRGGBB`
    Color(String),
    Text {
        lines: usize,
        chars: usize,
    },
    Copied {
        width: u32,
        height: u32,
    },
    /// Absolute region to record.
    Record(Rect),
}

fn close_overlays(app: &AppHandle) {
    for (label, w) in app.webview_windows() {
        if label.starts_with("snip-") {
            let _ = w.close();
        }
    }
    let _ = app.emit("snip://closed", ());
}

pub fn copy_image(img: &RgbaImage) -> Result<(), String> {
    let mut clip = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clip.set_image(arboard::ImageData {
        width: img.width() as usize,
        height: img.height() as usize,
        bytes: Cow::Borrowed(img.as_raw()),
    })
    .map_err(|e| crate::trf!("Zwischenablage: {e}", "Clipboard: {e}"))
}

pub fn copy_text(text: &str) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text))
        .map_err(|e| crate::trf!("Zwischenablage: {e}", "Clipboard: {e}"))
}

/// Uncompressed 32-bit top-down BMP: the webview decodes it instantly and we
/// skip PNG/JPEG encoding (hundreds of ms for a 4K frame in debug builds).
pub fn encode_bmp(img: &RgbaImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let data_len = (w * h * 4) as usize;
    let mut out = Vec::with_capacity(54 + data_len);
    // BITMAPFILEHEADER
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((54 + data_len) as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    // BITMAPINFOHEADER (negative height = top-down)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(-(h as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    for px in img.as_raw().as_chunks::<4>().0 {
        out.extend_from_slice(&[px[2], px[1], px[0], 255]);
    }
    out
}

/// Make everything outside the polygon transparent (even-odd scanline fill
/// at pixel centers – O(rows × edges), fast even for large selections).
pub fn apply_lasso(img: &mut RgbaImage, poly: &[(f64, f64)]) {
    let (w, h) = img.dimensions();
    let mut xs: Vec<f64> = Vec::with_capacity(poly.len());
    for y in 0..h {
        let cy = y as f64 + 0.5;
        xs.clear();
        for i in 0..poly.len() {
            let (x0, y0) = poly[i];
            let (x1, y1) = poly[(i + 1) % poly.len()];
            if (y0 <= cy) != (y1 <= cy) {
                xs.push(x0 + (cy - y0) / (y1 - y0) * (x1 - x0));
            }
        }
        xs.sort_by(f64::total_cmp);
        let mut inside_spans = xs.as_chunks::<2>().0.iter();
        let mut next = inside_spans.next();
        for x in 0..w {
            let cx = x as f64 + 0.5;
            while let Some(s) = next {
                if cx > s[1] {
                    next = inside_spans.next();
                } else {
                    break;
                }
            }
            let inside = next.is_some_and(|s| cx >= s[0] && cx <= s[1]);
            if !inside {
                img.get_pixel_mut(x, y).0[3] = 0;
            }
        }
    }
}

/// Visible top-level windows, top-most first, with their DWM frame bounds
/// (without the invisible resize border).
fn windows_list() -> Vec<(Rect, String)> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    };

    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: lp points to the Vec below for the duration of EnumWindows.
        let out = unsafe { &mut *(lp.0 as *mut Vec<(Rect, String)>) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return true.into();
            }
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == GetCurrentProcessId() {
                return true.into();
            }
            let mut cloaked = 0u32;
            let _ =
                DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4);
            if cloaked != 0 {
                return true.into();
            }
            let mut r = RECT::default();
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut r as *mut RECT as *mut _,
                std::mem::size_of::<RECT>() as u32,
            )
            .is_err()
            {
                return true.into();
            }
            let mut buf = [0u16; 256];
            let n = GetWindowTextW(hwnd, &mut buf);
            let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            if title.is_empty() || w < 40 || h < 30 || title == "Program Manager" {
                return true.into();
            }
            out.push((
                Rect {
                    x: r.left,
                    y: r.top,
                    w,
                    h,
                },
                title,
            ));
        }
        true.into()
    }

    let mut out: Vec<(Rect, String)> = Vec::new();
    // SAFETY: callback only accesses `out` through the pointer we pass.
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// Serve frozen frames to the overlay webviews: `snip://localhost/frame/<i>`.
pub fn protocol(app: &AppHandle, path: &str) -> tauri::http::Response<Vec<u8>> {
    let frame = path
        .trim_start_matches('/')
        .strip_prefix("frame/")
        .and_then(|i| i.split(['?', '/']).next()?.parse::<usize>().ok())
        .and_then(|i| app.state::<Snip>().frame_bmp(i));
    match frame {
        Some(bmp) => tauri::http::Response::builder()
            .header("Content-Type", "image/bmp")
            .header("Access-Control-Allow-Origin", "*")
            .header("Cache-Control", "no-store")
            .body(bmp.as_ref().clone())
            .unwrap_or_default(),
        None => tauri::http::Response::builder()
            .status(404)
            .body(Vec::new())
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lasso_triangle() {
        let mut img = RgbaImage::from_pixel(10, 10, xcap::image::Rgba([255, 0, 0, 255]));
        apply_lasso(&mut img, &[(0.0, 0.0), (10.0, 0.0), (0.0, 10.0)]);
        assert_eq!(img.get_pixel(1, 1).0[3], 255, "inside");
        assert_eq!(img.get_pixel(9, 9).0[3], 0, "outside");
        assert_eq!(img.get_pixel(4, 4).0[3], 255, "inside near diagonal");
        assert_eq!(img.get_pixel(6, 6).0[3], 0, "outside near diagonal");
    }

    #[test]
    fn lasso_concave() {
        // U shape: the notch in the middle must stay transparent.
        let mut img = RgbaImage::from_pixel(9, 9, xcap::image::Rgba([0, 0, 0, 255]));
        let u = [
            (0.0, 0.0),
            (3.0, 0.0),
            (3.0, 6.0),
            (6.0, 6.0),
            (6.0, 0.0),
            (9.0, 0.0),
            (9.0, 9.0),
            (0.0, 9.0),
        ];
        apply_lasso(&mut img, &u);
        assert_eq!(img.get_pixel(1, 1).0[3], 255);
        assert_eq!(img.get_pixel(4, 2).0[3], 0, "notch");
        assert_eq!(img.get_pixel(7, 1).0[3], 255);
        assert_eq!(img.get_pixel(4, 8).0[3], 255);
    }

    #[test]
    fn bmp_header() {
        let img = RgbaImage::from_pixel(3, 2, xcap::image::Rgba([10, 20, 30, 255]));
        let b = encode_bmp(&img);
        assert_eq!(&b[..2], b"BM");
        assert_eq!(b.len(), 54 + 3 * 2 * 4);
        assert_eq!(&b[54..58], &[30, 20, 10, 255], "BGRA order");
    }

    #[test]
    fn rect_intersect() {
        let a = Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 100,
        };
        let b = Rect {
            x: 50,
            y: -20,
            w: 100,
            h: 40,
        };
        assert_eq!(
            a.intersect(b),
            Some(Rect {
                x: 50,
                y: 0,
                w: 50,
                h: 20
            })
        );
        assert_eq!(
            a.intersect(Rect {
                x: 200,
                y: 0,
                w: 5,
                h: 5
            }),
            None
        );
    }
}
