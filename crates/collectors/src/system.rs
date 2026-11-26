use std::time::{Duration, Instant};

use island_proto::{
    now_ms, CpuStats, MemoryStats, NetworkStats, ProcessUsage, RawSensor, Snapshot, VolumeStats,
};
use sysinfo::{Disks, Networks, ProcessesToUpdate, System};

use crate::sidecar::Sidecar;
use crate::MetricsSource;

/// Free space changes slowly; no need to ask Windows every sample.
const VOLUME_REFRESH: Duration = Duration::from_secs(30);

/// Real hardware:
/// - CPU / RAM / processes / network / volumes via `sysinfo`
/// - GPU load and VRAM via DXGI + PDH (all vendors)
/// - temperatures, power, fans, drive health, battery via the sensor sidecar
pub struct SystemSource {
    sys: System,
    networks: Networks,
    disks: Disks,
    last_net: Instant,
    last_volumes: Option<Instant>,
    volumes: Vec<VolumeStats>,
    sidecar: Sidecar,
    raw: Vec<RawSensor>,
    #[cfg(windows)]
    gpu: Option<crate::gpu::GpuSampler>,
    #[cfg(windows)]
    perf_limit: Option<crate::perf_limit::PerfLimit>,
    #[cfg(windows)]
    fps: Option<crate::fps::FpsCounter>,
}

impl SystemSource {
    pub fn new() -> Result<Self, sysinfo::Error> {
        let mut sys = System::new()?;
        sys.refresh_cpu_all();
        sys.refresh_memory();
        sys.refresh_processes(ProcessesToUpdate::All, true);

        #[cfg(windows)]
        let gpu = match crate::gpu::GpuSampler::new() {
            Ok(g) => Some(g),
            Err(e) => {
                tracing::warn!("GPU sampler unavailable: {e}");
                None
            }
        };

        Ok(Self {
            sys,
            networks: Networks::new_with_refreshed_list()?,
            disks: Disks::new()?,
            last_net: Instant::now(),
            last_volumes: None,
            volumes: Vec::new(),
            sidecar: Sidecar::new(),
            raw: Vec::new(),
            #[cfg(windows)]
            gpu,
            #[cfg(windows)]
            perf_limit: crate::perf_limit::PerfLimit::new(),
            #[cfg(windows)]
            fps: crate::fps::FpsCounter::new(),
        })
    }

    fn process_name(&self, pid: u32) -> Option<String> {
        self.sys
            .process(sysinfo::Pid::from_u32(pid))
            .map(|p| p.name().to_string_lossy().into_owned())
    }

    fn refresh_volumes(&mut self) {
        if self
            .last_volumes
            .is_some_and(|t| t.elapsed() < VOLUME_REFRESH)
        {
            return;
        }
        self.last_volumes = Some(Instant::now());
        self.disks.refresh(true);
        self.volumes = self
            .disks
            .iter()
            .filter(|d| d.total_space() > 0 && !d.is_removable())
            .map(|d| VolumeStats {
                mount: d
                    .mount_point()
                    .to_string_lossy()
                    .trim_end_matches('\\')
                    .to_string(),
                label: d.name().to_string_lossy().into_owned(),
                free_bytes: d.available_space(),
                total_bytes: d.total_space(),
            })
            .collect();
    }
}

impl MetricsSource for SystemSource {
    fn name(&self) -> &'static str {
        "system"
    }

    fn raw_sensors(&self) -> Vec<RawSensor> {
        self.raw.clone()
    }

    fn sample(&mut self) -> Snapshot {
        self.sys.refresh_cpu_all();
        self.sys.refresh_memory();
        self.sys.refresh_processes(ProcessesToUpdate::All, true);

        let cpus = self.sys.cpus();
        let n_cpu = cpus.len().max(1) as f32;

        // Skip the "System Idle Process" (pid 0) — it is not real load.
        let mut top_cpu: Option<(&sysinfo::Pid, &sysinfo::Process)> = None;
        let mut top_mem: Option<(&sysinfo::Pid, &sysinfo::Process)> = None;
        for (pid, p) in self.sys.processes() {
            if pid.as_u32() == 0 {
                continue;
            }
            if top_cpu.is_none_or(|(_, b)| p.cpu_usage() > b.cpu_usage()) {
                top_cpu = Some((pid, p));
            }
            if top_mem.is_none_or(|(_, b)| p.memory() > b.memory()) {
                top_mem = Some((pid, p));
            }
        }
        let to_usage = |(pid, p): (&sysinfo::Pid, &sysinfo::Process), value: f64| ProcessUsage {
            pid: pid.as_u32(),
            name: p.name().to_string_lossy().into_owned(),
            value,
        };

        let cpu = CpuStats {
            name: cpus
                .first()
                .map(|c| c.brand().trim().to_string())
                .unwrap_or_default(),
            usage_pct: self.sys.global_cpu_usage(),
            per_core_pct: cpus.iter().map(|c| c.usage()).collect(),
            freq_mhz: cpus.iter().map(|c| c.frequency()).max().unwrap_or(0),
            top_process: top_cpu.map(|t| {
                let v = (t.1.cpu_usage() / n_cpu) as f64;
                to_usage(t, v)
            }),
            ..Default::default()
        };

        let memory = MemoryStats {
            used_bytes: self.sys.used_memory(),
            total_bytes: self.sys.total_memory(),
            top_process: top_mem.map(|t| {
                let v = t.1.memory() as f64;
                to_usage(t, v)
            }),
        };

        self.networks.refresh(true);
        let dt = self.last_net.elapsed().as_secs_f64().max(0.001);
        self.last_net = Instant::now();
        let (rx, tx) = self.networks.iter().fold((0u64, 0u64), |(rx, tx), (_, d)| {
            (rx + d.received(), tx + d.transmitted())
        });
        let network = NetworkStats {
            rx_bytes_per_sec: (rx as f64 / dt) as u64,
            tx_bytes_per_sec: (tx as f64 / dt) as u64,
            top_process: None,
        };

        #[cfg(windows)]
        let gpus = match self.gpu.as_mut() {
            Some(g) => {
                let mut gpus = g.sample();
                for gpu in &mut gpus {
                    if let Some(tp) = gpu.top_process.as_mut() {
                        if let Some(name) = self.process_name(tp.pid) {
                            tp.name = name;
                        }
                    }
                }
                gpus
            }
            None => Vec::new(),
        };
        #[cfg(not(windows))]
        let gpus = Vec::new();

        self.refresh_volumes();

        let mut snap = Snapshot {
            ts_ms: now_ms(),
            cpu,
            gpus,
            memory,
            network,
            volumes: self.volumes.clone(),
            ..Default::default()
        };

        #[cfg(windows)]
        {
            snap.cpu.perf_limit_pct = self.perf_limit.as_mut().and_then(|p| p.sample());
            if let Some(f) = self.fps.as_mut() {
                snap.fps = f.sample();
                for p in &mut snap.fps {
                    p.name = self.process_name(p.pid).unwrap_or_default();
                }
                // The desktop compositor presents constantly; it isn't a game.
                snap.fps.retain(|p| !p.name.eq_ignore_ascii_case("dwm.exe"));
            }
        }

        let (status, raw) = self.sidecar.sample();
        snap.sensor_status = status;
        crate::mapping::apply(&raw, &mut snap);
        self.raw = raw;
        snap
    }
}
