use std::time::Instant;

use island_proto::{
    now_ms, Alert, CpuStats, DriveStats, FanStats, GpuStats, GpuVendor, MemoryStats, NetworkStats,
    ProcessFps, ProcessUsage, SensorStatus, Severity, Snapshot, VolumeStats,
};

use crate::MetricsSource;

const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

/// Deterministic fake data for UI development and tests. No hardware access.
pub struct MockSource {
    start: Instant,
    alerts_sent: u32,
    /// Seconds between demo alerts; `None` disables them.
    alert_every_s: Option<u64>,
}

impl MockSource {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            alerts_sent: 0,
            alert_every_s: Some(30),
        }
    }

    pub fn without_alerts() -> Self {
        Self {
            alert_every_s: None,
            ..Self::new()
        }
    }

    fn wave(t: f64, period: f64, lo: f64, hi: f64) -> f64 {
        let x = (t / period * std::f64::consts::TAU).sin() * 0.5 + 0.5;
        lo + (hi - lo) * x
    }
}

impl Default for MockSource {
    fn default() -> Self {
        Self::new()
    }
}

impl MetricsSource for MockSource {
    fn name(&self) -> &'static str {
        "mock"
    }

    fn sample(&mut self) -> Snapshot {
        let t = self.start.elapsed().as_secs_f64();
        let cpu = Self::wave(t, 23.0, 8.0, 64.0) + Self::wave(t, 3.1, 0.0, 9.0);
        let gpu = Self::wave(t, 41.0, 12.0, 96.0);
        Snapshot {
            ts_ms: now_ms(),
            cpu: CpuStats {
                name: "Mock CPU 16-Core".into(),
                usage_pct: cpu as f32,
                per_core_pct: (0..16)
                    .map(|i| Self::wave(t + i as f64, 7.0, 0.0, cpu * 1.4).min(100.0) as f32)
                    .collect(),
                freq_mhz: Self::wave(t, 11.0, 3600.0, 5200.0) as u64,
                temp_c: Some(Self::wave(t, 23.0, 44.0, 78.0) as f32),
                power_w: Some(Self::wave(t, 23.0, 25.0, 110.0) as f32),
                perf_limit_pct: Some(100.0),
                top_process: Some(ProcessUsage {
                    pid: 4242,
                    name: "chrome.exe".into(),
                    value: cpu * 0.4,
                }),
            },
            gpus: vec![GpuStats {
                name: "Mock GPU 16 GB".into(),
                vendor: GpuVendor::Other,
                usage_pct: gpu as f32,
                vram_used_bytes: Some((Self::wave(t, 41.0, 2.0, 11.0) * GIB as f64) as u64),
                vram_total_bytes: Some(16 * GIB),
                temp_c: Some(Self::wave(t, 41.0, 38.0, 83.0) as f32),
                hotspot_c: Some(Self::wave(t, 41.0, 45.0, 95.0) as f32),
                power_w: Some(Self::wave(t, 41.0, 20.0, 260.0) as f32),
                fan_rpm: Some(Self::wave(t, 41.0, 0.0, 1900.0) as f32),
                top_process: Some(ProcessUsage {
                    pid: 777,
                    name: "game.exe".into(),
                    value: gpu * 0.9,
                }),
            }],
            memory: MemoryStats {
                used_bytes: (Self::wave(t, 60.0, 9.0, 15.0) * GIB as f64) as u64,
                total_bytes: 32 * GIB,
                top_process: Some(ProcessUsage {
                    pid: 4242,
                    name: "chrome.exe".into(),
                    value: (2.3 * GIB as f64),
                }),
            },
            network: NetworkStats {
                rx_bytes_per_sec: (Self::wave(t, 13.0, 0.05, 24.0) * MIB as f64) as u64,
                tx_bytes_per_sec: (Self::wave(t, 17.0, 0.01, 1.5) * MIB as f64) as u64,
                top_process: None,
            },
            drives: vec![DriveStats {
                name: "Mock NVMe 2TB".into(),
                temp_c: Some(Self::wave(t, 50.0, 36.0, 52.0) as f32),
                life_pct: Some(97.0),
            }],
            volumes: vec![VolumeStats {
                mount: "C:".into(),
                label: "System".into(),
                free_bytes: 120 * GIB,
                total_bytes: 1000 * GIB,
            }],
            fans: vec![FanStats {
                name: "CPU Fan".into(),
                rpm: Self::wave(t, 23.0, 700.0, 1600.0) as f32,
            }],
            battery: None,
            sensor_status: SensorStatus::Full,
            fps: vec![ProcessFps {
                pid: 777,
                name: "game.exe".into(),
                fps: Self::wave(t, 9.0, 118.0, 144.0) as f32,
            }],
        }
    }

    fn take_alerts(&mut self) -> Vec<Alert> {
        let Some(every) = self.alert_every_s else {
            return Vec::new();
        };
        let due = (self.start.elapsed().as_secs() / every) as u32;
        if due <= self.alerts_sent {
            return Vec::new();
        }
        self.alerts_sent = due;
        let de = crate::system_is_german();
        let t = |g: &'static str, e: &'static str| if de { g } else { e };
        let (severity, title, detail) = match due % 3 {
            1 => (
                Severity::Warning,
                "GPU 86 °C",
                t(
                    "Grafikkarte wird heiß – game.exe nutzt 94 %",
                    "Graphics card is getting hot – game.exe uses 94 %",
                ),
            ),
            2 => (
                Severity::Critical,
                t("GPU 89 °C – Grafikkarte überhitzt", "GPU 89 °C – graphics card overheating"),
                t("Seit 30 s über dem Grenzwert", "Above the limit for 30 s"),
            ),
            _ => (
                Severity::Info,
                t("Laufwerk C: fast voll", "Drive C: almost full"),
                t(
                    "Bei aktuellem Verbrauch in ca. 9 Tagen voll",
                    "Full in about 9 days at the current rate",
                ),
            ),
        };
        vec![Alert {
            id: format!("mock-{due}"),
            severity,
            title: title.into(),
            detail: detail.into(),
            ts_ms: now_ms(),
            source: None,
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_values_in_range() {
        let mut m = MockSource::without_alerts();
        let s = m.sample();
        assert!((0.0..=100.0).contains(&s.cpu.usage_pct));
        assert_eq!(s.gpus.len(), 1);
        assert!(s.memory.used_bytes <= s.memory.total_bytes);
        assert!(m.take_alerts().is_empty());
    }
}
