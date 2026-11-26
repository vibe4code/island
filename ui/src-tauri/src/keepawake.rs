//! "Wach bleiben": keep the PC (and display) from sleeping – forever, for a
//! while, or until a process (download, render, export) has finished.
//!
//! `SetThreadExecutionState` is per thread, so one long-lived thread owns
//! the state and re-applies it every few seconds.

use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sysinfo::{Pid, ProcessesToUpdate, System};
use tauri::{AppHandle, Emitter};
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Off,
    On,
    /// Until this unix time (ms).
    Until {
        until_ms: u64,
    },
    /// While this process is alive.
    Process {
        pid: u32,
        name: String,
    },
}

static MODE: Mutex<Mode> = Mutex::new(Mode::Off);

pub fn get() -> Mode {
    MODE.lock().map(|m| m.clone()).unwrap_or_default()
}

pub fn set(mode: Mode) {
    if let Ok(mut m) = MODE.lock() {
        *m = mode;
    }
}

fn now_ms() -> u64 {
    island_proto::now_ms()
}

/// Is the mode still in force? Ends timed/process modes when they expire.
fn still_active(mode: &Mode, sys: &mut System) -> bool {
    match mode {
        Mode::Off => false,
        Mode::On => true,
        Mode::Until { until_ms } => now_ms() < *until_ms,
        Mode::Process { pid, .. } => {
            let p = Pid::from_u32(*pid);
            sys.refresh_processes(ProcessesToUpdate::Some(&[p]), true);
            sys.process(p).is_some()
        }
    }
}

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("keepawake".into())
        .spawn(move || {
            let Ok(mut sys) = System::new() else { return };
            let mut last: Option<Mode> = None;
            loop {
                let mode = get();
                let active = still_active(&mode, &mut sys);
                if !active && mode != Mode::Off {
                    // Timer ran out or the process ended.
                    let what = match &mode {
                        Mode::Process { name, .. } => {
                            crate::trf!(
                                "{name} ist fertig – Standby wieder erlaubt",
                                "{name} is done – sleep allowed again"
                            )
                        }
                        _ => crate::i18n::tr("Wach bleiben beendet", "Keep awake ended").into(),
                    };
                    set(Mode::Off);
                    let _ = app.emit(
                        "island://toast",
                        serde_json::json!({ "text": what, "ok": true }),
                    );
                }
                // SAFETY: plain FFI; the flags stay in force while this thread lives.
                unsafe {
                    SetThreadExecutionState(if active {
                        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
                    } else {
                        ES_CONTINUOUS
                    });
                }
                let now = get();
                if last.as_ref() != Some(&now) {
                    let _ = app.emit("awake://mode", &now);
                    last = Some(now);
                }
                std::thread::sleep(Duration::from_secs(3));
            }
        })
        .expect("spawn keepawake thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_expire() {
        let mut sys = System::new().unwrap();
        assert!(!still_active(&Mode::Off, &mut sys));
        assert!(still_active(&Mode::On, &mut sys));
        assert!(!still_active(&Mode::Until { until_ms: 1 }, &mut sys));
        assert!(still_active(
            &Mode::Until {
                until_ms: now_ms() + 60_000
            },
            &mut sys
        ));
        let me = Mode::Process {
            pid: std::process::id(),
            name: "test".into(),
        };
        assert!(still_active(&me, &mut sys));
        let gone = Mode::Process {
            pid: 0xFFFF_FFF0,
            name: "weg".into(),
        };
        assert!(!still_active(&gone, &mut sys));
    }
}
