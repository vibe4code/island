//! "Hängende App beenden": the next click on any window picks its process;
//! the island then asks before ending it. Esc cancels.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use sysinfo::{Pid, ProcessesToUpdate, System};
use tauri::{AppHandle, Emitter};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetCursorPos, GetSystemMetrics, GetWindowTextW, GetWindowThreadProcessId,
    WindowFromPoint, GA_ROOT, SM_SWAPBUTTON,
};

#[derive(Serialize, Clone, Debug)]
pub struct Picked {
    pub pid: u32,
    pub name: String,
    pub title: String,
}

static PICKING: AtomicBool = AtomicBool::new(false);
const TIMEOUT: Duration = Duration::from_secs(20);

fn down(vk: i32) -> bool {
    // SAFETY: plain FFI query.
    (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0
}

fn primary() -> i32 {
    // SAFETY: plain FFI query.
    if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
        VK_RBUTTON.0 as i32
    } else {
        VK_LBUTTON.0 as i32
    }
}

/// Window + process under the cursor.
fn under_cursor() -> Option<Picked> {
    // SAFETY: plain FFI queries on handles from the system.
    unsafe {
        let mut p = POINT::default();
        GetCursorPos(&mut p).ok()?;
        let root = GetAncestor(WindowFromPoint(p), GA_ROOT);
        if root.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(root, Some(&mut pid));
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(root, &mut buf);
        let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        let mut sys = System::new().ok()?;
        sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
        let name = sys
            .process(Pid::from_u32(pid))
            .map(|p| p.name().to_string_lossy().into_owned())
            .unwrap_or_default();
        Some(Picked { pid, name, title })
    }
}

/// Wait (in the background) for the next click; emits `kill://picked` or
/// `kill://cancel`.
pub fn start(app: AppHandle) -> Result<(), String> {
    if PICKING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("killpick".into())
        .spawn(move || {
            let btn = primary();
            let t0 = Instant::now();
            // The click on the island button itself may still be held.
            while down(btn) && t0.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(15));
            }
            let mut result = None;
            while t0.elapsed() < TIMEOUT {
                if down(VK_ESCAPE.0 as i32) {
                    break;
                }
                if down(btn) {
                    while down(btn) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    result = under_cursor();
                    break;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            PICKING.store(false, Ordering::SeqCst);
            match result {
                Some(p) if p.pid > 4 && p.pid != std::process::id() => {
                    let _ = app.emit("kill://picked", &p);
                }
                Some(_) => {
                    let _ = app.emit(
                        "island://toast",
                        serde_json::json!({"text": crate::i18n::tr("Dieses Fenster kann Island nicht beenden", "Island can't close this window"), "ok": false}),
                    );
                    let _ = app.emit("kill://cancel", ());
                }
                None => {
                    let _ = app.emit("kill://cancel", ());
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}
