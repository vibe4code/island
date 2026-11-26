//! Shared types and the IPC protocol spoken over the named pipe between
//! `island-core` (service) and its clients (`island-ui`, `island` CLI).
//!
//! Framing: one JSON object per line (`\n`-delimited). Simple, debuggable,
//! and fast enough for a few messages per second.

use serde::{Deserialize, Serialize};

#[cfg(all(windows, feature = "client"))]
mod client;
#[cfg(all(windows, feature = "client"))]
pub use client::open_pipe;

/// Bump on any breaking change to the messages below.
pub const PROTOCOL_VERSION: u32 = 2;

/// Named pipe the core service listens on.
pub const PIPE_NAME: &str = r"\\.\pipe\island-core";

/// Sampling interval while every client shows the compact island.
pub const INTERVAL_IDLE_MS: u64 = 2000;
/// Sampling interval while at least one client shows details.
pub const INTERVAL_ACTIVE_MS: u64 = 500;

/// Messages sent from the core service to clients.
// Snapshots dominate the traffic and live only until serialized; boxing them
// would add an allocation per sample for no gain.
#[allow(clippy::large_enum_variant)]
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Hello {
        protocol: u32,
        version: String,
        backend: String,
    },
    Snapshot(Snapshot),
    Alert(Alert),
    /// The condition behind an alert is over (hysteresis passed).
    AlertCleared {
        id: String,
    },
    /// Answer to [`ClientMessage::GetSensors`].
    Sensors {
        status: SensorStatus,
        sensors: Vec<RawSensor>,
    },
}

/// Messages sent from clients to the core service.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// The client shows detailed data and wants a faster sampling rate.
    SetActive { active: bool },
    /// Request the full raw sensor list (debugging, `island sensors`).
    GetSensors,
    /// Show a message in the island (`island notify`, Claude Code hooks,
    /// build scripts). Broadcast to all clients as an [`Alert`].
    Notify {
        title: String,
        #[serde(default)]
        detail: String,
        #[serde(default = "default_notify_severity")]
        severity: Severity,
        /// e.g. "claude", "build" – shown as a small label.
        #[serde(default)]
        source: Option<String>,
    },
}

/// One sample of the whole machine.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Snapshot {
    /// Unix time in milliseconds.
    pub ts_ms: u64,
    pub cpu: CpuStats,
    pub gpus: Vec<GpuStats>,
    pub memory: MemoryStats,
    pub network: NetworkStats,
    /// Physical drives (temperature, health) – needs the sensor sidecar.
    pub drives: Vec<DriveStats>,
    /// Mounted volumes (free space) – always available.
    pub volumes: Vec<VolumeStats>,
    pub fans: Vec<FanStats>,
    pub battery: Option<BatteryStats>,
    pub sensor_status: SensorStatus,
    /// Processes currently presenting frames (games, Godot, video), busiest first.
    pub fps: Vec<ProcessFps>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct ProcessFps {
    pub pid: u32,
    pub name: String,
    pub fps: f32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct CpuStats {
    pub name: String,
    pub usage_pct: f32,
    pub per_core_pct: Vec<f32>,
    pub freq_mhz: u64,
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
    /// Windows "% Performance Limit": < 100 means the CPU is held back
    /// (thermal or power limits, or power-saving plans).
    pub perf_limit_pct: Option<f32>,
    /// `value` = share of total CPU in percent.
    pub top_process: Option<ProcessUsage>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct GpuStats {
    pub name: String,
    pub vendor: GpuVendor,
    pub usage_pct: f32,
    pub vram_used_bytes: Option<u64>,
    pub vram_total_bytes: Option<u64>,
    pub temp_c: Option<f32>,
    pub hotspot_c: Option<f32>,
    pub power_w: Option<f32>,
    pub fan_rpm: Option<f32>,
    /// `value` = busiest-engine utilization of that process in percent.
    pub top_process: Option<ProcessUsage>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct DriveStats {
    pub name: String,
    pub temp_c: Option<f32>,
    /// Remaining rated life in percent (SSD wear), 100 = new.
    pub life_pct: Option<f32>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct VolumeStats {
    /// e.g. "C:"
    pub mount: String,
    pub label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct FanStats {
    pub name: String,
    pub rpm: f32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct BatteryStats {
    pub charge_pct: Option<f32>,
    /// Full-charge vs. design capacity in percent.
    pub health_pct: Option<f32>,
}

/// State of the hardware sensor backend, so the UI can explain gaps.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SensorStatus {
    /// Sidecar runs with admin rights – all sensors available.
    Full,
    /// Sidecar runs without admin rights: GPU/drive temps only, no CPU temps.
    Limited,
    /// Sidecar missing or crashed – only Windows counters.
    #[default]
    Unavailable,
}

/// One raw reading from the sensor sidecar.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct RawSensor {
    pub hw: String,
    pub hw_type: String,
    pub name: String,
    pub kind: String,
    pub value: f32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    #[default]
    Other,
}

impl GpuVendor {
    pub fn from_pci_id(id: u32) -> Self {
        match id {
            0x10DE => Self::Nvidia,
            0x1002 | 0x1022 => Self::Amd,
            0x8086 => Self::Intel,
            _ => Self::Other,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct MemoryStats {
    pub used_bytes: u64,
    pub total_bytes: u64,
    /// `value` = resident memory in bytes.
    pub top_process: Option<ProcessUsage>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct NetworkStats {
    pub rx_bytes_per_sec: u64,
    pub tx_bytes_per_sec: u64,
    /// Per-process attribution arrives in phase 4 (ETW).
    pub top_process: Option<ProcessUsage>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct ProcessUsage {
    pub pid: u32,
    pub name: String,
    pub value: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Alert {
    pub id: String,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub ts_ms: u64,
    /// Set for messages from `island notify` (e.g. "claude"); `None` for rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

fn default_notify_severity() -> Severity {
    Severity::Info
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

/// Encode a message as one protocol line (including the trailing `\n`).
pub fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    let mut buf = serde_json::to_vec(msg).expect("protocol types always serialize");
    buf.push(b'\n');
    buf
}

/// Decode one protocol line (with or without trailing newline).
pub fn decode<'a, T: Deserialize<'a>>(line: &'a str) -> Result<T, serde_json::Error> {
    serde_json::from_str(line.trim_end())
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_server_messages() {
        let msgs = vec![
            ServerMessage::Hello {
                protocol: PROTOCOL_VERSION,
                version: "0.1.0".into(),
                backend: "mock".into(),
            },
            ServerMessage::Snapshot(Snapshot {
                ts_ms: 1,
                gpus: vec![GpuStats {
                    name: "GPU".into(),
                    vendor: GpuVendor::Nvidia,
                    usage_pct: 50.0,
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ServerMessage::Alert(Alert {
                id: "a".into(),
                severity: Severity::Critical,
                title: "t".into(),
                detail: "d".into(),
                ts_ms: 2,
                source: Some("claude".into()),
            }),
        ];
        for m in msgs {
            let line = encode(&m);
            assert_eq!(*line.last().unwrap(), b'\n');
            let s = std::str::from_utf8(&line).unwrap();
            assert_eq!(s.matches('\n').count(), 1, "must be exactly one line");
            let back: ServerMessage = decode(s).unwrap();
            assert_eq!(back, m);
        }
    }

    #[test]
    fn roundtrip_client_message() {
        let m = ClientMessage::SetActive { active: true };
        let line = encode(&m);
        let back: ClientMessage = decode(std::str::from_utf8(&line).unwrap()).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn vendor_ids() {
        assert_eq!(GpuVendor::from_pci_id(0x10DE), GpuVendor::Nvidia);
        assert_eq!(GpuVendor::from_pci_id(0x1002), GpuVendor::Amd);
        assert_eq!(GpuVendor::from_pci_id(0x8086), GpuVendor::Intel);
        assert_eq!(GpuVendor::from_pci_id(0x1414), GpuVendor::Other);
    }
}
