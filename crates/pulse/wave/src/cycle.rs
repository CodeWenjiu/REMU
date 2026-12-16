//! Shared cycle/time-base utilities.
//!
//! `property`, `value`, `plot` and `diff` all map between the *cycle domain*
//! (posedges of a clock, the unit users think in) and the *tick domain* (raw
//! waveform timestamps, the unit `value` samples in). The cycle list built by
//! [`build_cycles`] is the single source of truth for both.

use serde::Serialize;
use serde::ser::SerializeStruct;
use wellen::SignalRef;

use crate::SerdeRange;
use crate::WaveError;

/// A match point expressed in both time domains at once: the global cycle
/// number (posedge-clock count, the unit `--cycles` uses) and the raw tick.
/// JSON serializes as `{"cycle": 5, "tick": 5531}` so script consumers never
/// have to convert; text renders the cycle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CycleTick {
    pub(crate) cycle: u64,
    pub(crate) tick: u64,
}

impl Serialize for CycleTick {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut out = s.serialize_struct("CycleTick", 2)?;
        out.serialize_field("cycle", &self.cycle)?;
        out.serialize_field("tick", &self.tick)?;
        out.end()
    }
}

impl std::fmt::Display for CycleTick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.cycle)
    }
}

/// Build the cycle list for a scope: posedges of `clock_name`, or every
/// time-table entry when the clock signal is absent (ILA exports).
///
/// `clock_required` makes a missing clock an error (this is `property --on`
/// semantics: the user pinned a clock explicitly); otherwise it silently falls
/// back to the sample table (`plot`/`value` semantics).
pub(crate) fn build_cycles(
    wav: &mut wellen::simple::Waveform,
    scope_path: &str,
    clock_name: Option<&str>,
    clock_required: bool,
) -> Result<Vec<(usize, u64)>, WaveError> {
    Ok(edges(
        wav,
        clock_ref(wav, scope_path, clock_name, clock_required)?,
    ))
}

fn clock_ref(
    wav: &wellen::simple::Waveform,
    scope: &str,
    name: Option<&str>,
    required: bool,
) -> Result<Option<SignalRef>, WaveError> {
    let Some(name) = name else { return Ok(None) };
    let signal = crate::cmd::hierarchy::resolve_signals(wav.hierarchy(), scope, &[name.to_owned()])
        .ok()
        .and_then(|names| names.get(name).copied());
    if required && signal.is_none() {
        return Err(WaveError::Parse(format!(
            "clock signal '{name}' not found in scope '{scope}'"
        )));
    }
    Ok(signal)
}

pub(crate) type TimeBase = std::sync::Arc<Vec<(usize, u64)>>;
impl crate::Pulse {
    pub(crate) fn time_base(
        &mut self,
        scope: &str,
        clock: &str,
        required: bool,
    ) -> Result<TimeBase, WaveError> {
        let id = clock_ref(&self.wav, scope, Some(clock), required)?;
        if let Some((key, cycles)) = &self.clock_cache
            && *key == id
        {
            return Ok(cycles.clone());
        }
        let cycles = TimeBase::new(edges(&mut self.wav, id));
        self.clock_cache = Some((id, cycles.clone()));
        Ok(cycles)
    }
}

fn edges(wav: &mut wellen::simple::Waveform, id: Option<SignalRef>) -> Vec<(usize, u64)> {
    let Some(cs) = id else {
        return wav.time_table().iter().copied().enumerate().collect();
    };
    crate::cmd::hierarchy::load_missing(wav, std::iter::once(cs));
    let sig = wav.get_signal(cs).expect("clock signal not loaded");
    let tt = wav.time_table();
    let mut out = Vec::new();
    let mut prev = false;
    let mut previous_index = None;
    for (index, value) in sig.iter_changes() {
        if previous_index == Some(index) {
            continue;
        }
        previous_index = Some(index);
        let ti = index as usize;
        let v = crate::read::bit_value(value);
        if !prev && v {
            out.push((ti, tt[ti]));
        }
        prev = v;
    }
    out
}

/// Slice the full cycle list per a `--cycles` window (same semantics as
/// `property`/`plot`/`value`). Errors on an empty window.
pub(crate) fn slice_cycles(
    all_cycles: &[(usize, u64)],
    cycles: Option<SerdeRange<u64>>,
) -> Result<Vec<(usize, u64)>, WaveError> {
    let (from, to) = window_bounds(all_cycles.len(), cycles.as_ref());
    if from >= all_cycles.len() || from >= to {
        return Err(WaveError::Parse(format!(
            "--cycles {from}-{to}: empty window (trace has {} cycles)",
            all_cycles.len()
        )));
    }
    Ok(all_cycles[from..to].to_vec())
}

/// Resolve a `--cycles` window to `[from, to)`: `~N` takes the last N cycles,
/// open-ended ranges clamp to the trace length, an omitted window covers
/// everything.
pub(crate) fn window_bounds(n_cycles: usize, cycles: Option<&SerdeRange<u64>>) -> (usize, usize) {
    match cycles {
        Some(r) => {
            if let Some(n) = r.tail_n() {
                let n = (n as usize).min(n_cycles);
                (n_cycles - n, n_cycles)
            } else {
                (*r.0.start() as usize, (*r.0.end() as usize).min(n_cycles))
            }
        }
        None => (0, n_cycles),
    }
}
