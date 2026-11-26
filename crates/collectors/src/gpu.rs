//! Vendor-neutral GPU metrics: works for NVIDIA, AMD and Intel alike.
//!
//! - Adapters (name, vendor, VRAM size) come from DXGI.
//! - Utilization comes from the PDH counter `\GPU Engine(*)\Utilization Percentage`,
//!   the same source Task Manager uses. Instance names look like
//!   `pid_1234_luid_0x00000000_0x0000D1A5_phys_0_eng_0_engtype_3D`.
//! - VRAM usage comes from `\GPU Adapter Memory(*)\Dedicated Usage`
//!   (instances `luid_0x00000000_0x0000D1A5_phys_0`).
//!
//! Temperatures, power and fans come from the sensor sidecar (see `mapping`).

use std::collections::HashMap;

use island_proto::{GpuStats, GpuVendor, ProcessUsage};
use windows::core::{w, PCWSTR};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PDH_MORE_DATA,
};

const MICROSOFT_VENDOR_ID: u32 = 0x1414;

/// LUID as it appears in PDH instance names: `0x{high:08X}_0x{low:08X}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Luid {
    high: i32,
    low: u32,
}

struct Adapter {
    luid: Luid,
    name: String,
    vendor: GpuVendor,
    vram_total: u64,
}

pub(crate) struct GpuSampler {
    adapters: Vec<Adapter>,
    query: PDH_HQUERY,
    engine_counter: PDH_HCOUNTER,
    memory_counter: Option<PDH_HCOUNTER>,
}

// SAFETY: the PDH handles are only used from the thread that owns the sampler;
// the core moves the whole source onto one dedicated thread once.
unsafe impl Send for GpuSampler {}

impl GpuSampler {
    pub(crate) fn new() -> Result<Self, String> {
        let adapters = enumerate_adapters()?;
        if adapters.is_empty() {
            return Err("no hardware GPU found".into());
        }

        let mut query = PDH_HQUERY::default();
        // SAFETY: plain FFI calls with valid out-pointers.
        unsafe {
            let st = PdhOpenQueryW(PCWSTR::null(), 0, &mut query);
            if st != 0 {
                return Err(format!("PdhOpenQueryW: 0x{st:08X}"));
            }
            let mut engine_counter = PDH_HCOUNTER::default();
            let st = PdhAddEnglishCounterW(
                query,
                w!(r"\GPU Engine(*)\Utilization Percentage"),
                0,
                &mut engine_counter,
            );
            if st != 0 {
                PdhCloseQuery(query);
                return Err(format!("GPU engine counter missing: 0x{st:08X}"));
            }
            let mut memory_counter = PDH_HCOUNTER::default();
            let memory_counter = (PdhAddEnglishCounterW(
                query,
                w!(r"\GPU Adapter Memory(*)\Dedicated Usage"),
                0,
                &mut memory_counter,
            ) == 0)
                .then_some(memory_counter);
            // Rate counters need a first collection as baseline.
            PdhCollectQueryData(query);

            for a in &adapters {
                tracing::info!(
                    "GPU erkannt: {} ({:?}, {} MiB VRAM)",
                    a.name,
                    a.vendor,
                    a.vram_total / 1024 / 1024
                );
            }
            Ok(Self {
                adapters,
                query,
                engine_counter,
                memory_counter,
            })
        }
    }

    pub(crate) fn sample(&mut self) -> Vec<GpuStats> {
        // SAFETY: query handle is valid for the lifetime of self.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return Vec::new();
        }

        // (luid, engine index) -> summed utilization over all processes.
        let mut per_engine: HashMap<(Luid, u32), f64> = HashMap::new();
        // (luid, pid) -> max engine utilization of that process.
        let mut per_proc: HashMap<(Luid, u32), f64> = HashMap::new();
        for (name, value) in read_counter_array(self.engine_counter) {
            let Some(inst) = parse_engine_instance(&name) else {
                continue;
            };
            *per_engine.entry((inst.luid, inst.engine)).or_default() += value;
            let e = per_proc.entry((inst.luid, inst.pid)).or_default();
            *e = e.max(value);
        }

        let mut vram_used: HashMap<Luid, u64> = HashMap::new();
        if let Some(c) = self.memory_counter {
            for (name, value) in read_counter_array(c) {
                if let Some(luid) = parse_luid(&name) {
                    *vram_used.entry(luid).or_default() += value as u64;
                }
            }
        }

        self.adapters
            .iter()
            .map(|a| {
                let usage = per_engine
                    .iter()
                    .filter(|((l, _), _)| *l == a.luid)
                    .map(|(_, v)| *v)
                    .fold(0.0, f64::max)
                    .min(100.0);
                let top = per_proc
                    .iter()
                    .filter(|((l, pid), v)| *l == a.luid && *pid != 0 && **v >= 0.5)
                    .max_by(|a, b| a.1.total_cmp(b.1))
                    .map(|((_, pid), v)| ProcessUsage {
                        pid: *pid,
                        name: format!("PID {pid}"),
                        value: v.min(100.0),
                    });
                GpuStats {
                    name: a.name.clone(),
                    vendor: a.vendor,
                    usage_pct: usage as f32,
                    vram_used_bytes: vram_used.get(&a.luid).copied(),
                    vram_total_bytes: (a.vram_total > 0).then_some(a.vram_total),
                    top_process: top,
                    ..Default::default()
                }
            })
            .collect()
    }
}

impl Drop for GpuSampler {
    fn drop(&mut self) {
        // SAFETY: handle came from PdhOpenQueryW and is closed exactly once.
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

fn enumerate_adapters() -> Result<Vec<Adapter>, String> {
    // SAFETY: standard DXGI enumeration.
    unsafe {
        let factory: IDXGIFactory1 =
            CreateDXGIFactory1().map_err(|e| format!("CreateDXGIFactory1: {e}"))?;
        let mut out = Vec::new();
        let mut i = 0;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            i += 1;
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0
                || desc.VendorId == MICROSOFT_VENDOR_ID
            {
                continue;
            }
            let luid = Luid {
                high: desc.AdapterLuid.HighPart,
                low: desc.AdapterLuid.LowPart,
            };
            if out.iter().any(|a: &Adapter| a.luid == luid) {
                continue;
            }
            let len = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            out.push(Adapter {
                luid,
                name: String::from_utf16_lossy(&desc.Description[..len])
                    .trim()
                    .to_string(),
                vendor: GpuVendor::from_pci_id(desc.VendorId),
                vram_total: desc.DedicatedVideoMemory as u64,
            });
        }
        Ok(out)
    }
}

/// Read all instances of a wildcard counter as (instance name, value).
fn read_counter_array(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
    // SAFETY: two-call pattern; the buffer is sized by PDH and 8-byte aligned.
    unsafe {
        let mut size = 0u32;
        let mut count = 0u32;
        let st = PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, None);
        if st != PDH_MORE_DATA || size == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        let st = PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut size,
            &mut count,
            Some(items),
        );
        if st != 0 {
            return Vec::new();
        }
        let items = std::slice::from_raw_parts(items, count as usize);
        items
            .iter()
            // CStatus 0 = valid, 1 = new data; everything else is an error.
            .filter(|it| it.FmtValue.CStatus <= 1)
            .filter_map(|it| {
                let name = it.szName.to_string().ok()?;
                Some((name, it.FmtValue.Anonymous.doubleValue))
            })
            .collect()
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct EngineInstance {
    pid: u32,
    luid: Luid,
    engine: u32,
}

/// Parse `pid_1234_luid_0x00000000_0x0000D1A5_phys_0_eng_3_engtype_3D`.
pub(crate) fn parse_engine_instance(s: &str) -> Option<EngineInstance> {
    let rest = s.strip_prefix("pid_")?;
    let (pid, rest) = rest.split_once('_')?;
    let luid = parse_luid(rest)?;
    let eng_part = rest.split("_eng_").nth(1)?;
    let engine = eng_part.split('_').next()?.parse().ok()?;
    Some(EngineInstance {
        pid: pid.parse().ok()?,
        luid,
        engine,
    })
}

/// Find `luid_0xHHHHHHHH_0xLLLLLLLL` anywhere in an instance name.
pub(crate) fn parse_luid(s: &str) -> Option<Luid> {
    let idx = s.find("luid_0x")?;
    let mut parts = s[idx + "luid_".len()..].split('_');
    let high = parts.next()?.strip_prefix("0x")?;
    let low = parts.next()?.strip_prefix("0x")?;
    Some(Luid {
        high: u32::from_str_radix(high, 16).ok()? as i32,
        low: u32::from_str_radix(low, 16).ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_engine_instance() {
        let i =
            parse_engine_instance("pid_1234_luid_0x00000000_0x0000D1A5_phys_0_eng_3_engtype_3D")
                .unwrap();
        assert_eq!(i.pid, 1234);
        assert_eq!(i.engine, 3);
        assert_eq!(
            i.luid,
            Luid {
                high: 0,
                low: 0xD1A5
            }
        );
    }

    #[test]
    fn parses_memory_instance() {
        assert_eq!(
            parse_luid("luid_0x00000001_0x0000ABCD_phys_0"),
            Some(Luid {
                high: 1,
                low: 0xABCD
            })
        );
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_engine_instance("_Total").is_none());
        assert!(parse_luid("nope").is_none());
    }
}
