use std::collections::HashMap;
use std::ffi::c_void;

use super::StatSchema;
use crate::ffi::CosimApi;

/// Collects cosim RTL stat_* counters streamed from `cosim_iter_stats` via callback.
#[derive(Default)]
struct StatCollector {
    /// Signal name → assembled value (for derived-rule lookups and display).
    raw: HashMap<String, u64>,
    /// Signal name → actual RTL width, cross-checked against the schema.
    width: HashMap<String, u32>,
}

/// C callback: record one stat_* counter into the [`StatCollector`] behind `userdata`.
/// # Safety
/// `userdata` must point to a live `StatCollector` for the duration of the enumeration.
unsafe extern "C" fn collect_stat_cb(
    name: *const std::ffi::c_char,
    lo: u32,
    hi: u32,
    width: u32,
    userdata: *mut c_void,
) {
    let collector = unsafe { &mut *(userdata as *mut StatCollector) };
    let name = unsafe { std::ffi::CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned();
    let value = crate::assemble_stat_value(lo, hi, width);
    collector.raw.insert(name.clone(), value);
    collector.width.insert(name, width);
}

/// # Safety
/// `sim` must be a live instance created by `api`.
pub(super) unsafe fn read(
    api: &CosimApi,
    sim: *mut c_void,
    schema: &StatSchema,
) -> Result<HashMap<String, u64>, String> {
    let mut collector = StatCollector::default();
    let n = unsafe {
        api.iter_stats(
            sim,
            Some(collect_stat_cb),
            &mut collector as *mut _ as *mut c_void,
        )
    };
    if n < 0 {
        return Err("cosim_iter_stats failed: VPI unavailable (is --vpi enabled?)".to_string());
    }

    for c in &schema.counters {
        let Some(actual) = collector.width.get(&c.name) else {
            return Err(format!(
                "schema declares counter `{}` (source `{}`) but the RTL exposes no such signal (build mismatch)",
                c.name, c.source
            ));
        };
        if *actual != c.width {
            return Err(format!(
                "schema declares counter `{}` (source `{}`) as {}-bit but the RTL exposes it as {}-bit (build mismatch)",
                c.name, c.source, c.width, actual
            ));
        }
    }

    // The collector hands them out in hash order, so sort: warnings must not
    // reorder between runs.
    let mut undeclared: Vec<&str> = collector
        .raw
        .keys()
        .map(String::as_str)
        .filter(|n| schema.counter_index(n).is_none())
        .collect();
    undeclared.sort_unstable();
    for name in undeclared {
        eprintln!(
            "warning: cosim RTL exposes `{name}` but the schema does not declare it; ignoring"
        );
    }
    Ok(collector.raw)
}
