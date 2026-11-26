//! Overlay behaviour of the island window:
//! - docked flush to a monitor edge (top/bottom horizontal, left/right vertical)
//! - draggable: follows the cursor, flips orientation near side edges, snaps on release
//! - click-through everywhere except over the island itself (hover thread)
//! - hidden while a fullscreen game / presentation runs

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{Emitter, LogicalSize, Monitor, PhysicalPosition, WebviewWindow};

use crate::dock::{self, Area, DockConfig, Edge};

#[derive(Clone, Copy, Default)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[derive(Serialize, Clone, Copy)]
pub struct DockState {
    pub edge: Edge,
    pub dragging: bool,
}

pub struct Overlay {
    win: WebviewWindow,
    rect: Mutex<Option<Rect>>,
    dock: Mutex<DockConfig>,
    pub user_hidden: AtomicBool,
    fullscreen: AtomicBool,
    visible: AtomicBool,
    dragging: AtomicBool,
}

fn area_of(m: &Monitor) -> Area {
    let r = m.work_area();
    Area {
        x: r.position.x,
        y: r.position.y,
        w: r.size.width as i32,
        h: r.size.height as i32,
    }
}

impl Overlay {
    pub fn new(win: WebviewWindow) -> Self {
        Self {
            win,
            rect: Mutex::new(None),
            dock: Mutex::new(DockConfig::load()),
            user_hidden: AtomicBool::new(false),
            fullscreen: AtomicBool::new(false),
            visible: AtomicBool::new(false),
            dragging: AtomicBool::new(false),
        }
    }

    pub fn dock_state(&self) -> DockState {
        DockState {
            edge: self.dock.lock().map(|d| d.edge).unwrap_or_default(),
            dragging: self.dragging.load(Ordering::Relaxed),
        }
    }

    fn emit_dock(&self) {
        let _ = self.win.emit("island://dock", self.dock_state());
    }

    fn monitor_for(&self, cfg: &DockConfig) -> Option<Monitor> {
        let all = self.win.available_monitors().ok()?;
        cfg.monitor
            .as_ref()
            .and_then(|name| all.iter().find(|m| m.name() == Some(name)).cloned())
            .or_else(|| self.win.primary_monitor().ok().flatten())
            .or_else(|| all.into_iter().next())
    }

    /// Size and position the window according to the saved dock config.
    pub fn place(&self) -> tauri::Result<()> {
        let cfg = self.dock.lock().map(|d| d.clone()).unwrap_or_default();
        if let Some(m) = self.monitor_for(&cfg) {
            let (w, h) = dock::logical_size(cfg.edge);
            self.win.set_size(LogicalSize::new(w, h))?;
            let (x, y) = dock::docked_pos(cfg.edge, area_of(&m), cfg.offset, m.scale_factor());
            self.win.set_position(PhysicalPosition::new(x, y))?;
        }
        self.win.set_ignore_cursor_events(true)?;
        self.refresh_visibility();
        Ok(())
    }

    /// Tray "Zurück nach oben": default dock (top center of primary monitor).
    pub fn reset_dock(&self) {
        if let Ok(mut d) = self.dock.lock() {
            *d = DockConfig::default();
            d.save();
        }
        let _ = self.place();
        self.emit_dock();
    }

    pub fn set_rect(&self, x: f64, y: f64, w: f64, h: f64) {
        if let Ok(mut r) = self.rect.lock() {
            *r = Some(Rect { x, y, w, h });
        }
    }

    pub fn refresh_visibility(&self) {
        let want =
            !self.user_hidden.load(Ordering::Relaxed) && !self.fullscreen.load(Ordering::Relaxed);
        if self.visible.swap(want, Ordering::Relaxed) != want {
            let _ = if want {
                self.win.show()
            } else {
                self.win.hide()
            };
        }
    }

    pub fn spawn_threads(self: Arc<Self>) {
        let me = self.clone();
        std::thread::Builder::new()
            .name("hover".into())
            .spawn(move || me.hover_loop())
            .expect("spawn hover thread");
        std::thread::Builder::new()
            .name("fullscreen".into())
            .spawn(move || self.fullscreen_loop())
            .expect("spawn fullscreen thread");
    }

    /// Start dragging (called by the frontend once the pointer moved a bit).
    pub fn begin_drag(self: &Arc<Self>) {
        if self.dragging.swap(true, Ordering::Relaxed) {
            return;
        }
        let me = self.clone();
        std::thread::Builder::new()
            .name("drag".into())
            .spawn(move || me.drag_loop())
            .expect("spawn drag thread");
    }

    fn drag_loop(&self) {
        let mut edge = self.dock_state().edge;
        self.emit_dock();
        let mut last: Option<(Monitor, i32, i32)> = None;

        while primary_button_down() {
            if let Some((cx, cy)) = cursor_pos() {
                if let Ok(Some(m)) = self.win.monitor_from_point(cx as f64, cy as f64) {
                    let e = dock::nearest_edge(area_of(&m), cx, cy);
                    if e != edge {
                        edge = e;
                        if let Ok(mut d) = self.dock.lock() {
                            d.edge = e;
                        }
                        let (w, h) = dock::logical_size(e);
                        let _ = self.win.set_size(LogicalSize::new(w, h));
                        self.emit_dock();
                    }
                    let (x, y) = dock::drag_pos(edge, cx, cy, m.scale_factor());
                    let _ = self.win.set_position(PhysicalPosition::new(x, y));
                    last = Some((m, cx, cy));
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }

        if let Some((m, cx, cy)) = last {
            let area = area_of(&m);
            let scale = m.scale_factor();
            let offset = dock::offset_from_cursor(edge, area, cx, cy, scale);
            let target = dock::docked_pos(edge, area, offset, scale);
            self.animate_to(target);
            if let Ok(mut d) = self.dock.lock() {
                *d = DockConfig {
                    edge,
                    offset,
                    monitor: m.name().cloned(),
                };
                d.save();
            }
        }
        self.dragging.store(false, Ordering::Relaxed);
        self.emit_dock();
    }

    /// Short ease-out glide into the docked position.
    fn animate_to(&self, (tx, ty): (i32, i32)) {
        let Ok(start) = self.win.outer_position() else {
            let _ = self.win.set_position(PhysicalPosition::new(tx, ty));
            return;
        };
        let (sx, sy) = (start.x as f64, start.y as f64);
        const DUR: Duration = Duration::from_millis(180);
        let t0 = Instant::now();
        loop {
            let t = (t0.elapsed().as_secs_f64() / DUR.as_secs_f64()).min(1.0);
            let k = 1.0 - (1.0 - t).powi(3);
            let x = sx + (tx as f64 - sx) * k;
            let y = sy + (ty as f64 - sy) * k;
            let _ = self
                .win
                .set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
            if t >= 1.0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// The window ignores the mouse until the cursor is over the island.
    /// While ignoring, the webview gets no mouse events, so hover is detected
    /// here by polling the cursor position (~30 Hz, negligible cost).
    fn hover_loop(&self) {
        let mut inside = false;
        loop {
            std::thread::sleep(Duration::from_millis(33));
            let now_inside = self.dragging.load(Ordering::Relaxed)
                || (self.visible.load(Ordering::Relaxed) && self.cursor_inside());
            if now_inside != inside {
                inside = now_inside;
                let _ = self.win.set_ignore_cursor_events(!inside);
                let _ = self.win.emit("island://hover", inside);
            }
        }
    }

    fn cursor_inside(&self) -> bool {
        let Some(r) = self.rect.lock().ok().and_then(|r| *r) else {
            return false;
        };
        let Some((cx, cy)) = cursor_pos() else {
            return false;
        };
        let (Ok(pos), Ok(scale)) = (self.win.outer_position(), self.win.scale_factor()) else {
            return false;
        };
        let lx = (cx - pos.x) as f64 / scale;
        let ly = (cy - pos.y) as f64 / scale;
        // Small tolerance so the edge doesn't flicker.
        const M: f64 = 4.0;
        lx >= r.x - M && lx <= r.x + r.w + M && ly >= r.y - M && ly <= r.y + r.h + M
    }

    fn fullscreen_loop(&self) {
        loop {
            let fs = fullscreen_app_running();
            if self.fullscreen.swap(fs, Ordering::Relaxed) != fs {
                tracing::info!(
                    "Vollbild {} – Insel {}",
                    if fs { "erkannt" } else { "beendet" },
                    if fs { "ausgeblendet" } else { "eingeblendet" }
                );
                self.refresh_visibility();
            }
            std::thread::sleep(Duration::from_millis(1500));
        }
    }
}

#[cfg(windows)]
fn cursor_pos() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    // SAFETY: valid out-pointer.
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some((p.x, p.y))
}

/// Physical state of the *primary* button (respects swapped mouse buttons).
#[cfg(windows)]
fn primary_button_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
    // SAFETY: plain FFI queries.
    unsafe {
        let key = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        (GetAsyncKeyState(key.0 as i32) as u16 & 0x8000) != 0
    }
}

/// True while a fullscreen D3D app, a "busy" fullscreen app or presentation
/// mode is active (same signal Windows uses to suppress notifications).
#[cfg(windows)]
fn fullscreen_app_running() -> bool {
    use windows::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    // SAFETY: plain FFI query.
    match unsafe { SHQueryUserNotificationState() } {
        Ok(s) => s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE,
        Err(_) => false,
    }
}
