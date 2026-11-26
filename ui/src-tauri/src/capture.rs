//! Full-screen capture and keeping Island's own windows out of every capture.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::WebviewWindow;

/// Set once `WDA_EXCLUDEFROMCAPTURE` worked for the island window.
static ISLAND_EXCLUDED: AtomicBool = AtomicBool::new(false);

/// Hide a window from screenshots and recordings (Windows 10 2004+). It stays
/// visible on screen. Returns false on older systems.
pub fn exclude_from_capture(win: &WebviewWindow) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    };
    let Ok(h) = win.hwnd() else { return false };
    let hwnd = HWND(h.0);
    // SAFETY: valid window handle owned by this process.
    unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) }.is_ok()
}

pub fn exclude_island(win: &WebviewWindow) {
    let ok = exclude_from_capture(win);
    ISLAND_EXCLUDED.store(ok, Ordering::Relaxed);
    if !ok {
        tracing::warn!("Insel kann nicht von Aufnahmen ausgenommen werden – blende sie kurz aus");
    }
}

/// Capture the monitor the island sits on and copy it to the clipboard.
pub fn full_screen_to_clipboard(win: &WebviewWindow) -> Result<(u32, u32), String> {
    let pos = win.outer_position().map_err(|e| e.to_string())?;
    let size = win.outer_size().map_err(|e| e.to_string())?;
    let (cx, cy) = (
        pos.x + size.width as i32 / 2,
        pos.y + size.height as i32 / 2,
    );

    // Fallback for old Windows: hide the island for the moment of capture.
    let hide = !ISLAND_EXCLUDED.load(Ordering::Relaxed) && win.is_visible().unwrap_or(false);
    if hide {
        let _ = win.hide();
        std::thread::sleep(Duration::from_millis(180));
    }
    let shot = xcap::Monitor::from_point(cx, cy).and_then(|m| m.capture_image());
    if hide {
        let _ = win.show();
    }
    let img =
        shot.map_err(|e| crate::trf!("Aufnahme fehlgeschlagen: {e}", "Capture failed: {e}"))?;
    crate::snip::copy_image(&img)?;
    let dims = img.dimensions();
    crate::captures::save_image(tauri::Manager::app_handle(win), img);
    Ok(dims)
}
