//! Wohlbefinden: break reminders (eyes 20-20-20, stand up, drink) and
//! screen time per app. Both only count *active* time – after 5 minutes
//! without keyboard/mouse input you already had a break.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use sysinfo::{Pid, ProcessesToUpdate, System};
use tauri::{AppHandle, Emitter};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const TICK: Duration = Duration::from_secs(5);
/// No input for this long = away (no screen time, break counters reset).
const AWAY: Duration = Duration::from_secs(5 * 60);
/// Idle this long = not counted as screen time (reading still counts).
const IDLE_SCREEN: Duration = Duration::from_secs(2 * 60);
const KEEP_DAYS: usize = 14;

/// (settings key, every N active minutes, (title de, en), (detail de, en))
#[allow(clippy::type_complexity)]
const REMINDERS: &[(&str, u64, (&str, &str), (&str, &str))] = &[
    (
        "pausen_augen",
        20,
        ("Augenpause", "Eye break"),
        (
            "20 Sekunden auf etwas in 6 m Entfernung schauen",
            "Look at something 20 feet (6 m) away for 20 seconds",
        ),
    ),
    (
        "pausen_aufstehen",
        60,
        ("Kurz aufstehen", "Stand up"),
        (
            "Eine Stunde am Stück – einmal strecken",
            "An hour without a break – time to stretch",
        ),
    ),
    (
        "pausen_trinken",
        90,
        ("Etwas trinken", "Drink something"),
        ("Ein Glas Wasser tut gut", "A glass of water helps"),
    ),
];

fn idle() -> Duration {
    let mut li = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: plain FFI queries.
    unsafe {
        if !GetLastInputInfo(&mut li).as_bool() {
            return Duration::ZERO;
        }
        let now = windows::Win32::System::SystemInformation::GetTickCount();
        Duration::from_millis(now.wrapping_sub(li.dwTime) as u64)
    }
}

fn fullscreen() -> bool {
    use windows::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    // SAFETY: plain FFI query.
    matches!(unsafe { SHQueryUserNotificationState() },
        Ok(s) if s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE)
}

fn today() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: plain FFI query.
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

/// date → app → seconds
type Usage = BTreeMap<String, BTreeMap<String, u64>>;
static USAGE: Mutex<Option<Usage>> = Mutex::new(None);

fn load() -> Usage {
    crate::settings::data_file("screentime.json")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save(u: &Usage) {
    if let Some(p) = crate::settings::data_file("screentime.json") {
        if let Ok(s) = serde_json::to_string(u) {
            let _ = std::fs::write(p, s);
        }
    }
}

/// Pretty app name: "chrome.exe" → "chrome".
fn app_name(exe: &str) -> String {
    exe.trim_end_matches(".exe")
        .trim_end_matches(".EXE")
        .to_string()
}

#[derive(Serialize)]
pub struct ScreenTime {
    /// Top apps today (name, seconds).
    pub today: Vec<(String, u64)>,
    pub today_total: u64,
    /// Last 7 days (date, total seconds), oldest first.
    pub week: Vec<(String, u64)>,
}

pub fn screen_time() -> ScreenTime {
    let guard = USAGE.lock().ok();
    let u = guard
        .as_ref()
        .and_then(|g| g.as_ref())
        .cloned()
        .unwrap_or_default();
    let day = today();
    let mut apps: Vec<(String, u64)> = u
        .get(&day)
        .map(|m| m.iter().map(|(k, v)| (k.clone(), *v)).collect())
        .unwrap_or_default();
    apps.sort_by_key(|a| std::cmp::Reverse(a.1));
    let today_total = apps.iter().map(|a| a.1).sum();
    apps.truncate(8);
    let week = u
        .iter()
        .rev()
        .take(7)
        .map(|(d, m)| (d.clone(), m.values().sum()))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    ScreenTime {
        today: apps,
        today_total,
        week,
    }
}

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("wellbeing".into())
        .spawn(move || {
            if let Ok(mut u) = USAGE.lock() {
                *u = Some(load());
            }
            let Ok(mut sys) = System::new() else { return };
            let mut active = Duration::ZERO;
            let mut fired = [0u64; 3];
            let mut last_save = Instant::now();
            loop {
                std::thread::sleep(TICK);
                let idle = idle();

                // --- breaks -------------------------------------------------
                if idle >= AWAY {
                    active = Duration::ZERO;
                    fired = [0; 3];
                } else {
                    active += TICK;
                    let mins = active.as_secs() / 60;
                    for (i, (key, every, title, detail)) in REMINDERS.iter().enumerate() {
                        let due = mins / every;
                        if due > fired[i] && crate::settings::get_bool(key) && !fullscreen() {
                            fired[i] = due;
                            let _ = app.emit(
                                "island://alert",
                                serde_json::json!({
                                    "id": format!("pause-{key}-{}", island_proto::now_ms()),
                                    "severity": "info",
                                    "title": crate::i18n::tr(title.0, title.1),
                                    "detail": crate::i18n::tr(detail.0, detail.1),
                                    "ts_ms": island_proto::now_ms(),
                                }),
                            );
                        } else if due > fired[i] {
                            fired[i] = due;
                        }
                    }
                }

                // --- screen time ---------------------------------------------
                if idle < IDLE_SCREEN {
                    let mut pid = 0u32;
                    // SAFETY: plain FFI queries.
                    unsafe {
                        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
                    }
                    if pid != 0 {
                        let p = Pid::from_u32(pid);
                        sys.refresh_processes(ProcessesToUpdate::Some(&[p]), true);
                        if let Some(name) = sys
                            .process(p)
                            .map(|x| app_name(&x.name().to_string_lossy()))
                        {
                            if let Ok(mut g) = USAGE.lock() {
                                let u = g.get_or_insert_with(Usage::new);
                                *u.entry(today()).or_default().entry(name).or_default() +=
                                    TICK.as_secs();
                                while u.len() > KEEP_DAYS {
                                    let first = u.keys().next().cloned();
                                    if let Some(k) = first {
                                        u.remove(&k);
                                    }
                                }
                            }
                        }
                    }
                }
                if last_save.elapsed() > Duration::from_secs(60) {
                    last_save = Instant::now();
                    if let Ok(g) = USAGE.lock() {
                        if let Some(u) = g.as_ref() {
                            save(u);
                        }
                    }
                }
            }
        })
        .expect("spawn wellbeing thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_today() {
        assert_eq!(app_name("chrome.exe"), "chrome");
        assert_eq!(today().len(), 10);
        assert!(idle() < Duration::from_secs(60 * 60 * 24 * 365));
    }
}
