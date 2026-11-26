//! Clipboard history: the last texts and images you copied, searchable,
//! one click puts an entry back on the clipboard.
//!
//! Privacy: kept in memory only (gone when Island quits). Content that
//! password managers mark as private (`ExcludeClipboardContentFromMonitorProcessing`,
//! `CanIncludeInClipboardHistory = 0`) is never recorded – the same rules the
//! Windows clipboard history (Win+V) follows.

use std::io::Cursor;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use xcap::image::{imageops, RgbaImage};

const MAX_ITEMS: usize = 40;
const MAX_IMAGES: usize = 8;
const PREVIEW_CHARS: usize = 300;

#[derive(Clone)]
enum Content {
    Text(String),
    Image(Arc<RgbaImage>),
}

#[derive(Clone)]
struct Entry {
    id: u64,
    ts_ms: u64,
    content: Content,
    /// PNG data URL thumbnail for images.
    thumb: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct Item {
    pub id: u64,
    pub ts_ms: u64,
    pub kind: &'static str,
    /// Text preview, or "1920 × 1080" for images.
    pub preview: String,
    pub thumb: Option<String>,
}

#[derive(Default)]
pub struct History {
    entries: Mutex<Vec<Entry>>,
    /// Clipboard sequence number of our own writes – not re-recorded.
    own_seq: Mutex<Option<u32>>,
}

fn now_ms() -> u64 {
    island_proto::now_ms()
}

impl History {
    pub fn items(&self) -> Vec<Item> {
        self.entries
            .lock()
            .map(|e| {
                e.iter()
                    .map(|x| match &x.content {
                        Content::Text(t) => Item {
                            id: x.id,
                            ts_ms: x.ts_ms,
                            kind: "text",
                            preview: t.chars().take(PREVIEW_CHARS).collect(),
                            thumb: None,
                        },
                        Content::Image(i) => Item {
                            id: x.id,
                            ts_ms: x.ts_ms,
                            kind: "image",
                            preview: format!("{} × {}", i.width(), i.height()),
                            thumb: x.thumb.clone(),
                        },
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn push(&self, content: Content) -> bool {
        let Ok(mut e) = self.entries.lock() else {
            return false;
        };
        // Same text again → move it to the top instead of duplicating.
        if let Content::Text(t) = &content {
            if t.trim().is_empty() {
                return false;
            }
            if let Some(pos) = e
                .iter()
                .position(|x| matches!(&x.content, Content::Text(o) if o == t))
            {
                let mut old = e.remove(pos);
                old.ts_ms = now_ms();
                e.insert(0, old);
                return true;
            }
        }
        let thumb = match &content {
            Content::Image(i) => thumbnail(i),
            Content::Text(_) => None,
        };
        static ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        e.insert(
            0,
            Entry {
                id: ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                ts_ms: now_ms(),
                content,
                thumb,
            },
        );
        // Limits: total entries and (memory-heavy) images.
        let mut images = 0;
        e.retain(|x| {
            if matches!(x.content, Content::Image(_)) {
                images += 1;
                images <= MAX_IMAGES
            } else {
                true
            }
        });
        e.truncate(MAX_ITEMS);
        true
    }

    /// Put an entry back on the clipboard (and to the top of the list).
    pub fn copy(&self, id: u64) -> Result<(), String> {
        let entry = {
            let mut e = self.entries.lock().map_err(|e| e.to_string())?;
            let pos = e
                .iter()
                .position(|x| x.id == id)
                .ok_or(crate::i18n::tr("Eintrag nicht gefunden", "Entry not found"))?;
            let mut x = e.remove(pos);
            x.ts_ms = now_ms();
            e.insert(0, x.clone());
            x
        };
        match &entry.content {
            Content::Text(t) => crate::snip::copy_text(t)?,
            Content::Image(i) => crate::snip::copy_image(i)?,
        }
        if let Ok(mut s) = self.own_seq.lock() {
            *s = Some(sequence());
        }
        Ok(())
    }

    pub fn delete(&self, id: u64) {
        if let Ok(mut e) = self.entries.lock() {
            e.retain(|x| x.id != id);
        }
    }

    /// Full text of an entry (the list only carries previews).
    pub fn text(&self, id: u64) -> Option<String> {
        let e = self.entries.lock().ok()?;
        e.iter()
            .find(|x| x.id == id)
            .and_then(|x| match &x.content {
                Content::Text(t) => Some(t.clone()),
                Content::Image(_) => None,
            })
    }

    /// Drop every text entry equal to `t` (used for secrets entered in the
    /// Tresor page, in case they were copied from somewhere).
    pub fn forget_text(&self, t: &str) {
        if let Ok(mut e) = self.entries.lock() {
            e.retain(|x| !matches!(&x.content, Content::Text(o) if o.trim() == t.trim()));
        }
    }

    pub fn clear(&self) {
        if let Ok(mut e) = self.entries.lock() {
            e.clear();
        }
    }
}

fn thumbnail(img: &RgbaImage) -> Option<String> {
    use base64::Engine;
    let t = imageops::thumbnail(
        img,
        160.min(img.width()),
        (160 * img.height() / img.width().max(1)).clamp(1, 120),
    );
    let mut png = Vec::new();
    t.write_to(&mut Cursor::new(&mut png), xcap::image::ImageFormat::Png)
        .ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    ))
}

fn sequence() -> u32 {
    // SAFETY: plain FFI query.
    unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

/// True if the current clipboard content asks not to be recorded.
fn is_private() -> bool {
    use windows::core::w;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        RegisterClipboardFormatW,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    // SAFETY: plain clipboard queries; the clipboard is closed again.
    unsafe {
        let exclude = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        if IsClipboardFormatAvailable(exclude).is_ok() {
            return true;
        }
        let allow = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        if IsClipboardFormatAvailable(allow).is_ok() && OpenClipboard(None).is_ok() {
            let mut private = false;
            if let Ok(h) = GetClipboardData(allow) {
                let p = GlobalLock(windows::Win32::Foundation::HGLOBAL(h.0)) as *const u32;
                if !p.is_null() {
                    private = *p == 0;
                    let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(h.0));
                }
            }
            let _ = CloseClipboard();
            return private;
        }
        false
    }
}

pub fn spawn(app: AppHandle, history: Arc<History>) {
    std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            let mut last = sequence();
            loop {
                std::thread::sleep(Duration::from_millis(400));
                let seq = sequence();
                if seq == last {
                    continue;
                }
                last = seq;
                if history.own_seq.lock().ok().and_then(|s| *s) == Some(seq) || is_private() {
                    continue;
                }
                // Let the source app finish writing all formats.
                std::thread::sleep(Duration::from_millis(80));
                let Ok(mut clip) = arboard::Clipboard::new() else {
                    continue;
                };
                let content = if let Ok(t) = clip.get_text() {
                    Some(Content::Text(t))
                } else if let Ok(img) = clip.get_image() {
                    RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
                        .map(|i| Content::Image(Arc::new(i)))
                } else {
                    None
                };
                if let Some(c) = content {
                    if history.push(c) {
                        let _ = app.emit("clip://items", history.items());
                    }
                }
            }
        })
        .expect("spawn clipboard thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedupes_and_limits() {
        let h = History::default();
        h.push(Content::Text("a".into()));
        h.push(Content::Text("b".into()));
        h.push(Content::Text("a".into()));
        let items = h.items();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].preview, "a", "re-copied text moves to the top");
        assert!(!h.push(Content::Text("   ".into())), "blank ignored");
        for i in 0..60 {
            h.push(Content::Text(format!("t{i}")));
        }
        assert_eq!(h.items().len(), MAX_ITEMS);
        for _ in 0..12 {
            h.push(Content::Image(Arc::new(RgbaImage::new(4, 4))));
        }
        assert_eq!(
            h.items().iter().filter(|i| i.kind == "image").count(),
            MAX_IMAGES
        );
        assert!(h.items()[0]
            .thumb
            .as_deref()
            .unwrap_or("")
            .starts_with("data:image/png"));
    }
}
