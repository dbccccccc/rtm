//! Thin wrapper around PDH performance counter queries (used for GPU and CPU speed counters).

use super::util::{from_wide_ptr, pcwstr, wide};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::core::PCWSTR;

pub struct Query(PDH_HQUERY);

// The handle is only ever used from the sampler thread.
unsafe impl Send for Query {}

pub struct Counter(PDH_HCOUNTER);
unsafe impl Send for Counter {}

impl Query {
    pub fn new() -> Option<Query> {
        let mut q = PDH_HQUERY::default();
        let rc = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut q) };
        (rc == 0 && !q.is_invalid()).then_some(Query(q))
    }

    /// Add a counter by its English (locale independent) path.
    pub fn add(&self, path: &str) -> Option<Counter> {
        let wpath = wide(path);
        let mut c = PDH_HCOUNTER::default();
        let rc = unsafe { PdhAddEnglishCounterW(self.0, pcwstr(&wpath), 0, &mut c) };
        (rc == 0 && !c.is_invalid()).then_some(Counter(c))
    }

    pub fn collect(&self) -> bool {
        unsafe { PdhCollectQueryData(self.0) == 0 }
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.0);
        }
    }
}

impl Counter {
    pub fn value(&self) -> Option<f64> {
        let mut v = PDH_FMT_COUNTERVALUE::default();
        let rc = unsafe { PdhGetFormattedCounterValue(self.0, PDH_FMT_DOUBLE, None, &mut v) };
        if rc != 0 || v.CStatus > 1 {
            return None;
        }
        let d = unsafe { v.Anonymous.doubleValue };
        d.is_finite().then_some(d)
    }

    /// Values of a wildcard counter as `(instance name, value)`.
    pub fn array(&self) -> Vec<(String, f64)> {
        let mut out = Vec::new();
        unsafe {
            let mut size = 0u32;
            let mut count = 0u32;
            let rc =
                PdhGetFormattedCounterArrayW(self.0, PDH_FMT_DOUBLE, &mut size, &mut count, None);
            if rc != PDH_MORE_DATA || size == 0 {
                return out;
            }
            // u64 backing store keeps the item structs aligned.
            let mut buf = vec![0u64; (size as usize).div_ceil(8) + 8];
            let mut size2 = (buf.len() * 8) as u32;
            let rc = PdhGetFormattedCounterArrayW(
                self.0,
                PDH_FMT_DOUBLE,
                &mut size2,
                &mut count,
                Some(buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W),
            );
            if rc != 0 {
                return out;
            }
            let items = std::slice::from_raw_parts(
                buf.as_ptr() as *const PDH_FMT_COUNTERVALUE_ITEM_W,
                count as usize,
            );
            out.reserve(items.len());
            for it in items {
                if it.FmtValue.CStatus > 1 {
                    continue;
                }
                let v = it.FmtValue.Anonymous.doubleValue;
                if v.is_finite() {
                    out.push((from_wide_ptr(it.szName.0), v));
                }
            }
        }
        out
    }
}
