//! Metric sources for island-core.
//!
//! Every source implements [`MetricsSource`]. The core owns exactly one source
//! on a dedicated thread (some backends hold COM / PDH handles that are not
//! `Send`-safe to share), and calls [`MetricsSource::sample`] on its schedule.
//!
//! When a backend is unavailable (no GPU counters, no sensor sidecar, no admin
//! rights) the source degrades: the value stays empty and the cause is logged.

#[cfg(windows)]
mod fps;
#[cfg(windows)]
mod gpu;
pub mod mapping;
mod mock;
#[cfg(windows)]
mod perf_limit;
mod sidecar;
mod system;

/// Windows display language is German (LANGID primary language 0x07).
/// Picks the language of texts shown to the user (demo alerts).
pub(crate) fn system_is_german() -> bool {
    #[cfg(windows)]
    {
        let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
        id & 0x3ff == 0x07
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub use mock::MockSource;
pub use system::SystemSource;

use island_proto::{Alert, RawSensor, Snapshot};

pub trait MetricsSource {
    /// Short identifier shown in `island status` (e.g. "system", "mock").
    fn name(&self) -> &'static str;

    /// Take one sample of the machine. Must not panic on missing hardware.
    fn sample(&mut self) -> Snapshot;

    /// Raw readings of the last sample (for `island sensors`).
    fn raw_sensors(&self) -> Vec<RawSensor> {
        Vec::new()
    }

    /// Alerts produced by the source itself since the last call.
    /// Real alerts come from the rules engine; the mock source uses this to
    /// demo the alert state of the island.
    fn take_alerts(&mut self) -> Vec<Alert> {
        Vec::new()
    }
}
