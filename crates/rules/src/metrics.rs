//! Flattens a snapshot into named metrics the rules can refer to.

use island_proto::Snapshot;

#[derive(Debug, Clone, PartialEq)]
pub struct Metric {
    pub key: &'static str,
    /// GPU name, drive name, volume mount – `None` for single-instance metrics.
    pub entity: Option<String>,
    pub value: f64,
}

/// Every key usable in a rule's `when`.
pub const METRIC_KEYS: &[&str] = &[
    "cpu.usage_pct",
    "cpu.temp_c",
    "cpu.power_w",
    "cpu.perf_limit_pct",
    "gpu.usage_pct",
    "gpu.temp_c",
    "gpu.hotspot_c",
    "gpu.power_w",
    "gpu.vram_pct",
    "ram.used_pct",
    "drive.temp_c",
    "drive.life_pct",
    "volume.free_pct",
    "volume.free_gb",
    "battery.health_pct",
    "battery.charge_pct",
    "net.rx_mbps",
    "net.tx_mbps",
];

pub fn metrics(s: &Snapshot) -> Vec<Metric> {
    let mut out = Vec::with_capacity(32);
    let mut push = |key: &'static str, entity: Option<&str>, v: Option<f64>| {
        if let Some(value) = v.filter(|v| v.is_finite()) {
            out.push(Metric {
                key,
                entity: entity.map(str::to_string),
                value,
            });
        }
    };

    push("cpu.usage_pct", None, Some(s.cpu.usage_pct as f64));
    push("cpu.temp_c", None, s.cpu.temp_c.map(f64::from));
    push("cpu.power_w", None, s.cpu.power_w.map(f64::from));
    push(
        "cpu.perf_limit_pct",
        None,
        s.cpu.perf_limit_pct.map(f64::from),
    );

    for g in &s.gpus {
        let e = Some(g.name.as_str());
        push("gpu.usage_pct", e, Some(g.usage_pct as f64));
        push("gpu.temp_c", e, g.temp_c.map(f64::from));
        push("gpu.hotspot_c", e, g.hotspot_c.map(f64::from));
        push("gpu.power_w", e, g.power_w.map(f64::from));
        if let (Some(u), Some(t)) = (g.vram_used_bytes, g.vram_total_bytes) {
            if t > 0 {
                push("gpu.vram_pct", e, Some(u as f64 / t as f64 * 100.0));
            }
        }
    }

    if s.memory.total_bytes > 0 {
        push(
            "ram.used_pct",
            None,
            Some(s.memory.used_bytes as f64 / s.memory.total_bytes as f64 * 100.0),
        );
    }

    for d in &s.drives {
        let e = Some(d.name.as_str());
        push("drive.temp_c", e, d.temp_c.map(f64::from));
        push("drive.life_pct", e, d.life_pct.map(f64::from));
    }

    for v in s.volumes.iter().filter(|v| v.total_bytes > 0) {
        let e = Some(v.mount.as_str());
        push(
            "volume.free_pct",
            e,
            Some(v.free_bytes as f64 / v.total_bytes as f64 * 100.0),
        );
        push(
            "volume.free_gb",
            e,
            Some(v.free_bytes as f64 / 1024f64.powi(3)),
        );
    }

    if let Some(b) = &s.battery {
        push("battery.health_pct", None, b.health_pct.map(f64::from));
        push("battery.charge_pct", None, b.charge_pct.map(f64::from));
    }

    const MBIT: f64 = 1_000_000.0 / 8.0;
    push(
        "net.rx_mbps",
        None,
        Some(s.network.rx_bytes_per_sec as f64 / MBIT),
    );
    push(
        "net.tx_mbps",
        None,
        Some(s.network.tx_bytes_per_sec as f64 / MBIT),
    );

    debug_assert!(out.iter().all(|m| METRIC_KEYS.contains(&m.key)));
    out
}
