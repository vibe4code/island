//! Frames per second of every process that presents frames – games, Godot,
//! video players – counted from the Windows graphics kernel's ETW events
//! (`Microsoft-Windows-DxgKrnl`), the same signal PresentMon uses. Works for
//! DirectX, Vulkan and OpenGL alike. Needs admin rights (the service has them).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ferrisetw::provider::{EventFilter, Provider};
use ferrisetw::trace::{stop_trace_by_name, UserTrace};
use ferrisetw::{EventRecord, SchemaLocator};
use island_proto::ProcessFps;

const SESSION: &str = "IslandFps";
const DXGKRNL: &str = "802ec45a-1e99-4b83-9920-87c98277ba9d";

/// One event per presented frame, depending on the present path:
/// 166 Blit_Info, 168 Flip_Info, 171 PresentHistory_Start,
/// 215 PresentHistoryDetailed_Start, 252 FlipMultiPlaneOverlay_Info.
/// A frame can produce several of these, so per process we take the
/// busiest id instead of summing.
const PRESENT_IDS: [u16; 5] = [166, 168, 171, 215, 252];

type Counts = Arc<Mutex<HashMap<(u32, u16), u32>>>;

pub(crate) struct FpsCounter {
    counts: Counts,
    trace: Option<UserTrace>,
    since: Instant,
}

impl FpsCounter {
    pub(crate) fn new() -> Option<Self> {
        // A crashed previous run may have left the session behind.
        let _ = stop_trace_by_name(SESSION);
        let counts: Counts = Arc::default();
        let c = counts.clone();
        let provider = Provider::by_guid(DXGKRNL)
            .any(u64::MAX)
            .level(4)
            .add_filter(EventFilter::ByEventIds(PRESENT_IDS.to_vec()))
            .add_callback(move |rec: &EventRecord, _: &SchemaLocator| {
                let id = rec.event_id();
                if PRESENT_IDS.contains(&id) {
                    if let Ok(mut m) = c.lock() {
                        *m.entry((rec.process_id(), id)).or_default() += 1;
                    }
                }
            })
            .build();
        match UserTrace::new()
            .named(SESSION.into())
            .enable(provider)
            .start_and_process()
        {
            Ok(trace) => {
                tracing::info!("FPS-Messung aktiv (DxgKrnl-ETW)");
                Some(Self {
                    counts,
                    trace: Some(trace),
                    since: Instant::now(),
                })
            }
            Err(e) => {
                tracing::warn!("FPS measurement unavailable (admin rights required): {e:?}");
                None
            }
        }
    }

    /// Frames per second since the last call, busiest processes first.
    pub(crate) fn sample(&mut self) -> Vec<ProcessFps> {
        let secs = self.since.elapsed().as_secs_f32().max(0.2);
        self.since = Instant::now();
        let counts = self
            .counts
            .lock()
            .map(|mut m| std::mem::take(&mut *m))
            .unwrap_or_default();
        rates(&counts, secs)
    }
}

/// Per process: the busiest present event id, divided by the time span.
pub(crate) fn rates(counts: &HashMap<(u32, u16), u32>, secs: f32) -> Vec<ProcessFps> {
    let mut best: HashMap<u32, u32> = HashMap::new();
    for (&(pid, _), &n) in counts {
        let b = best.entry(pid).or_default();
        *b = (*b).max(n);
    }
    let mut out: Vec<ProcessFps> = best
        .into_iter()
        .filter(|&(pid, _)| pid > 4)
        .map(|(pid, n)| ProcessFps {
            pid,
            name: String::new(),
            fps: n as f32 / secs,
        })
        .filter(|p| p.fps >= 1.0)
        .collect();
    out.sort_by(|a, b| b.fps.total_cmp(&a.fps));
    out.truncate(8);
    out
}

impl Drop for FpsCounter {
    fn drop(&mut self) {
        if let Some(t) = self.trace.take() {
            let _ = t.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busiest_id_wins_not_sum() {
        let mut c = HashMap::new();
        // Game: 120 flips and 120 history events in one second = 120 fps.
        c.insert((1000, 168), 120);
        c.insert((1000, 215), 120);
        // Video player at 30 fps, idle app below 1 fps, system pid ignored.
        c.insert((2000, 171), 30);
        c.insert((3000, 166), 0);
        c.insert((4, 168), 500);
        let r = rates(&c, 1.0);
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].pid, r[0].fps), (1000, 120.0));
        assert_eq!((r[1].pid, r[1].fps), (2000, 30.0));
    }
}
