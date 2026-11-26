//! Stromkosten: integrates the measured power of CPU + main GPU (from the
//! core's snapshots) plus a configurable base load for the rest of the PC,
//! and converts it with your price per kWh. Time with a game running
//! (busiest GPU process presenting frames) is counted separately.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Instant;

use island_proto::Snapshot;
use serde::{Deserialize, Serialize};

const KEEP_DAYS: usize = 31;
/// Gaps longer than this (sleep, service restart) are not integrated.
const MAX_GAP_S: f64 = 15.0;

#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug, PartialEq)]
pub struct Day {
    pub kwh: f64,
    pub game_kwh: f64,
}

struct State {
    days: BTreeMap<String, Day>,
    last: Option<Instant>,
    last_save: Instant,
    watts: f64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn today() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: plain FFI query.
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

fn file() -> Option<std::path::PathBuf> {
    crate::settings::data_file("energy.json")
}

/// Current draw estimate in W and whether a game is running.
pub fn watts(s: &Snapshot, base: f64) -> (f64, bool) {
    let gpu = s
        .gpus
        .iter()
        .max_by_key(|g| g.vram_total_bytes.unwrap_or(0));
    let cpu_w = s.cpu.power_w.unwrap_or(0.0) as f64;
    let gpu_w = gpu.and_then(|g| g.power_w).unwrap_or(0.0) as f64;
    let game = gpu.is_some_and(|g| {
        g.usage_pct > 20.0
            && g.top_process
                .as_ref()
                .is_some_and(|tp| s.fps.iter().any(|f| f.pid == tp.pid && f.fps >= 20.0))
    });
    (cpu_w + gpu_w + base, game)
}

/// Feed every snapshot from the core.
pub fn record(s: &Snapshot) {
    let base = crate::settings::get_f64("grundlast_watt");
    let (w, game) = watts(s, base);
    let Ok(mut g) = STATE.lock() else { return };
    let st = g.get_or_insert_with(|| State {
        days: file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default(),
        last: None,
        last_save: Instant::now(),
        watts: 0.0,
    });
    st.watts = w;
    let now = Instant::now();
    if let Some(prev) = st.last {
        let dt = now.duration_since(prev).as_secs_f64();
        if dt <= MAX_GAP_S {
            let kwh = w * dt / 3_600_000.0;
            let d = st.days.entry(today()).or_default();
            d.kwh += kwh;
            if game {
                d.game_kwh += kwh;
            }
        }
    }
    st.last = Some(now);
    while st.days.len() > KEEP_DAYS {
        let first = st.days.keys().next().cloned();
        if let Some(k) = first {
            st.days.remove(&k);
        }
    }
    if st.last_save.elapsed().as_secs() > 60 {
        st.last_save = now;
        if let (Some(p), Ok(t)) = (file(), serde_json::to_string(&st.days)) {
            let _ = std::fs::write(p, t);
        }
    }
}

#[derive(Serialize)]
pub struct Report {
    pub watts: f64,
    pub price_cent: f64,
    pub today_kwh: f64,
    pub today_eur: f64,
    pub game_eur: f64,
    pub month_eur: f64,
    /// Last 7 days (date, €), oldest first.
    pub week: Vec<(String, f64)>,
}

pub fn report() -> Report {
    let price = crate::settings::get_f64("strompreis_cent");
    let eur = |kwh: f64| kwh * price / 100.0;
    let g = STATE.lock().ok();
    let st = g.as_ref().and_then(|g| g.as_ref());
    let days = st.map(|s| s.days.clone()).unwrap_or_default();
    let t = days.get(&today()).copied().unwrap_or_default();
    let month = today()[..7].to_string();
    Report {
        watts: st.map(|s| s.watts).unwrap_or(0.0),
        price_cent: price,
        today_kwh: t.kwh,
        today_eur: eur(t.kwh),
        game_eur: eur(t.game_kwh),
        month_eur: days
            .iter()
            .filter(|(d, _)| d.starts_with(&month))
            .map(|(_, d)| eur(d.kwh))
            .sum(),
        week: days
            .iter()
            .rev()
            .take(7)
            .map(|(d, v)| (d.clone(), eur(v.kwh)))
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use island_proto::{CpuStats, GpuStats, ProcessFps, ProcessUsage};

    #[test]
    fn watts_and_game_detection() {
        let mut s = Snapshot {
            cpu: CpuStats {
                power_w: Some(50.0),
                ..Default::default()
            },
            gpus: vec![
                GpuStats {
                    power_w: Some(49.0),
                    vram_total_bytes: Some(1),
                    ..Default::default()
                },
                GpuStats {
                    power_w: Some(200.0),
                    vram_total_bytes: Some(16),
                    usage_pct: 90.0,
                    top_process: Some(ProcessUsage {
                        pid: 7,
                        name: "game.exe".into(),
                        value: 90.0,
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        // iGPU (small VRAM) is ignored, base load added.
        assert_eq!(watts(&s, 60.0), (310.0, false));
        s.fps = vec![ProcessFps {
            pid: 7,
            name: "game.exe".into(),
            fps: 144.0,
        }];
        assert!(watts(&s, 60.0).1);
    }
}
