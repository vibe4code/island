//! `\Processor Information(_Total)\% Performance Limit` – below 100 the CPU
//! is held back (thermal/power limits or a power-saving plan).

use windows::core::{w, PCWSTR};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
};

pub(crate) struct PerfLimit {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

// SAFETY: used only from the sampler thread that owns it.
unsafe impl Send for PerfLimit {}

impl PerfLimit {
    pub(crate) fn new() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        let mut counter = PDH_HCOUNTER::default();
        // SAFETY: valid out-pointers; the query is closed on error.
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            if PdhAddEnglishCounterW(
                query,
                w!(r"\Processor Information(_Total)\% Performance Limit"),
                0,
                &mut counter,
            ) != 0
            {
                PdhCloseQuery(query);
                return None;
            }
            PdhCollectQueryData(query);
        }
        Some(Self { query, counter })
    }

    pub(crate) fn sample(&mut self) -> Option<f32> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: handles valid for the lifetime of self.
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            if PdhGetFormattedCounterValue(self.counter, PDH_FMT_DOUBLE, None, &mut value) != 0
                || value.CStatus > 1
            {
                return None;
            }
            Some(value.Anonymous.doubleValue as f32)
        }
    }
}

impl Drop for PerfLimit {
    fn drop(&mut self) {
        // SAFETY: closed exactly once.
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}
