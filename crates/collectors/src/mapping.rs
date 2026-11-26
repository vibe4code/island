//! Turns the flat raw sensor list from the sidecar into the typed snapshot
//! fields. Pure functions → unit-testable without hardware.
//!
//! Sensor names follow LibreHardwareMonitor conventions; several vendors
//! use different names for the same thing, hence the priority lists.

use island_proto::{BatteryStats, DriveStats, FanStats, RawSensor, Snapshot};

const CPU_TEMP: &[&str] = &[
    "CPU Package",
    "Core (Tctl/Tdie)",
    "Core (Tdie)",
    "Core (Tctl)",
    "Tctl/Tdie",
    "Core Average",
    "CPU Core",
];
const CPU_POWER: &[&str] = &["Package", "CPU Package"];
const GPU_TEMP: &[&str] = &["GPU Core", "GPU Temperature"];
const GPU_HOTSPOT: &[&str] = &["GPU Hot Spot", "GPU Hotspot"];
const GPU_POWER: &[&str] = &["GPU Package", "GPU Power", "GPU Board Power", "GPU Core"];
const DRIVE_TEMP: &[&str] = &["Temperature", "Composite Temperature", "Temperature 1"];

fn pick<'a>(
    sensors: impl Iterator<Item = &'a RawSensor> + Clone,
    kind: &str,
    names: &[&str],
) -> Option<f32> {
    names.iter().find_map(|n| {
        sensors
            .clone()
            .find(|s| s.kind == kind && s.name == *n && s.value > 0.0)
            .map(|s| s.value)
    })
}

fn norm(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Merge sidecar readings into a snapshot built from Windows counters.
pub fn apply(raw: &[RawSensor], snap: &mut Snapshot) {
    let cpu = raw.iter().filter(|s| s.hw_type == "Cpu");
    snap.cpu.temp_c = pick(cpu.clone(), "Temperature", CPU_TEMP);
    snap.cpu.power_w = pick(cpu, "Power", CPU_POWER);

    // GPUs: match DXGI adapters to LHM hardware by normalized name.
    for gpu in &mut snap.gpus {
        let key = norm(&gpu.name);
        let sensors = raw
            .iter()
            .filter(|s| s.hw_type.starts_with("Gpu") && norm(&s.hw) == key);
        gpu.temp_c = pick(sensors.clone(), "Temperature", GPU_TEMP);
        gpu.hotspot_c = pick(sensors.clone(), "Temperature", GPU_HOTSPOT);
        gpu.power_w = pick(sensors.clone(), "Power", GPU_POWER);
        // 0 rpm is real (zero-fan mode), so no `> 0` filter here.
        gpu.fan_rpm = sensors.clone().find(|s| s.kind == "Fan").map(|s| s.value);
    }

    snap.drives = group_by_hw(raw, "Storage")
        .into_iter()
        .map(|(name, s)| {
            let life = s
                .iter()
                .find(|x| x.kind == "Level" && x.name == "Remaining Life")
                .map(|x| x.value)
                .or_else(|| {
                    s.iter()
                        .find(|x| x.kind == "Level" && x.name == "Percentage Used")
                        .map(|x| (100.0 - x.value).max(0.0))
                });
            DriveStats {
                temp_c: pick(s.iter().copied(), "Temperature", DRIVE_TEMP),
                life_pct: life,
                name,
            }
        })
        .collect();

    snap.fans = raw
        .iter()
        .filter(|s| {
            s.kind == "Fan"
                && s.value > 0.0
                && matches!(
                    s.hw_type.as_str(),
                    "SuperIO" | "Motherboard" | "Cooler" | "EmbeddedController"
                )
        })
        .map(|s| FanStats {
            name: s.name.clone(),
            rpm: s.value,
        })
        .collect();

    let bat: Vec<_> = raw.iter().filter(|s| s.hw_type == "Battery").collect();
    snap.battery = (!bat.is_empty()).then(|| BatteryStats {
        charge_pct: bat
            .iter()
            .find(|s| s.name == "Charge Level")
            .map(|s| s.value),
        health_pct: bat
            .iter()
            .find(|s| s.name == "Degradation Level")
            .map(|s| (100.0 - s.value).clamp(0.0, 100.0)),
    });
}

fn group_by_hw<'a>(raw: &'a [RawSensor], hw_type: &str) -> Vec<(String, Vec<&'a RawSensor>)> {
    let mut out: Vec<(String, Vec<&RawSensor>)> = Vec::new();
    for s in raw.iter().filter(|s| s.hw_type == hw_type) {
        match out.iter_mut().find(|(n, _)| *n == s.hw) {
            Some((_, v)) => v.push(s),
            None => out.push((s.hw.clone(), vec![s])),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use island_proto::GpuStats;

    fn s(hw: &str, hw_type: &str, name: &str, kind: &str, value: f32) -> RawSensor {
        RawSensor {
            hw: hw.into(),
            hw_type: hw_type.into(),
            name: name.into(),
            kind: kind.into(),
            value,
        }
    }

    #[test]
    fn maps_amd_system() {
        let raw = vec![
            s(
                "AMD Ryzen 7 7700",
                "Cpu",
                "Core (Tctl/Tdie)",
                "Temperature",
                61.0,
            ),
            s("AMD Ryzen 7 7700", "Cpu", "Package", "Power", 48.0),
            s(
                "AMD Radeon RX 7900 GRE",
                "GpuAmd",
                "GPU Core",
                "Temperature",
                46.0,
            ),
            s(
                "AMD Radeon RX 7900 GRE",
                "GpuAmd",
                "GPU Hot Spot",
                "Temperature",
                52.0,
            ),
            s(
                "AMD Radeon RX 7900 GRE",
                "GpuAmd",
                "GPU Package",
                "Power",
                50.0,
            ),
            s("AMD Radeon RX 7900 GRE", "GpuAmd", "GPU Fan", "Fan", 0.0),
            s(
                "Samsung SSD 990 PRO 2TB",
                "Storage",
                "Temperature",
                "Temperature",
                41.0,
            ),
            s(
                "Samsung SSD 990 PRO 2TB",
                "Storage",
                "Percentage Used",
                "Level",
                3.0,
            ),
            s("Nuvoton NCT6799D", "SuperIO", "Fan #2", "Fan", 1180.0),
            s("Nuvoton NCT6799D", "SuperIO", "Fan #3", "Fan", 0.0),
        ];
        let mut snap = Snapshot {
            gpus: vec![GpuStats {
                name: "AMD Radeon RX 7900 GRE".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        apply(&raw, &mut snap);
        assert_eq!(snap.cpu.temp_c, Some(61.0));
        assert_eq!(snap.cpu.power_w, Some(48.0));
        let g = &snap.gpus[0];
        assert_eq!(
            (g.temp_c, g.hotspot_c, g.power_w, g.fan_rpm),
            (Some(46.0), Some(52.0), Some(50.0), Some(0.0))
        );
        assert_eq!(snap.drives.len(), 1);
        assert_eq!(snap.drives[0].temp_c, Some(41.0));
        assert_eq!(snap.drives[0].life_pct, Some(97.0));
        assert_eq!(snap.fans.len(), 1, "stopped fans are skipped");
        assert!(snap.battery.is_none());
    }

    #[test]
    fn zero_cpu_temp_means_unknown() {
        // Without PawnIO/admin LHM reports 0 °C instead of nothing.
        let raw = vec![s("CPU", "Cpu", "Core (Tctl/Tdie)", "Temperature", 0.0)];
        let mut snap = Snapshot::default();
        apply(&raw, &mut snap);
        assert_eq!(snap.cpu.temp_c, None);
    }

    #[test]
    fn battery_health_from_degradation() {
        let raw = vec![
            s("Battery", "Battery", "Charge Level", "Level", 80.0),
            s("Battery", "Battery", "Degradation Level", "Level", 12.0),
        ];
        let mut snap = Snapshot::default();
        apply(&raw, &mut snap);
        let b = snap.battery.unwrap();
        assert_eq!((b.charge_pct, b.health_pct), (Some(80.0), Some(88.0)));
    }
}
