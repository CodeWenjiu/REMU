//! Shared signal-value reads (bit, integer, and full classification).
//!
//! The bit/u64 accessors and the [`SignalValue`] classifier are the single
//! source of truth for "what `SignalValueRef` variants mean"; each command
//! renders the classification in its own shape (SVG levels, radix strings, log
//! values) without re-matching on wellen types.

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SignalValue {
    Bit(bool),
    Vector { value: u64, width: usize },
    X(String),
    Missing,
}

pub(crate) fn classify(sig: &wellen::Signal, tt_idx: u32) -> SignalValue {
    let Some(off) = sig.get_offset(tt_idx) else {
        return SignalValue::Missing;
    };
    let v = sig.get_value_at(&off, 0);
    match v {
        wellen::SignalValueRef::BitVec(bv) if bv.width() == 1 => match bv.get_bit(0).as_ascii() {
            '1' => SignalValue::Bit(true),
            '0' => SignalValue::Bit(false),
            _ => SignalValue::X(bv.get_bit(0).as_ascii().to_string()),
        },
        other => {
            let width = other.width().unwrap_or(32) as usize;
            match u64::try_from(other) {
                Ok(n) => SignalValue::Vector { value: n, width },
                Err(_) => SignalValue::X(format!("{other}")),
            }
        }
    }
}

/// Read one bit at a time-table index; for a multi-bit vector this is the
/// **most-significant** bit (`format!` renders MSB-first).
#[cfg(test)]
pub(crate) fn read_bit(sig: &wellen::Signal, tt_idx: u32) -> bool {
    sig.get_offset(tt_idx)
        .is_some_and(|off| bit_value(sig.get_value_at(&off, 0)))
}

pub(crate) fn bit_value(value: wellen::SignalValueRef<'_>) -> bool {
    match value {
        wellen::SignalValueRef::BitVec(bv) => {
            bv.get_bit(bv.width().saturating_sub(1)).as_ascii() == '1'
        }
        _ => false,
    }
}

#[derive(Clone)]
pub(crate) struct Cursor<'a> {
    signal: &'a wellen::Signal,
    next: std::cell::Cell<usize>,
}
impl<'a> Cursor<'a> {
    pub(crate) fn new(signal: &'a wellen::Signal) -> Self {
        Self {
            signal,
            next: std::cell::Cell::new(0),
        }
    }
    fn index(&self, tick: u32) -> Option<usize> {
        let times = self.signal.time_indices();
        let mut next = self.next.get();
        if (next > 0 && times[next - 1] > tick) || times.get(next + 8).is_some_and(|&t| t <= tick) {
            next = times.partition_point(|&t| t <= tick);
        } else {
            while next < times.len() && times[next] <= tick {
                next += 1;
            }
        }
        self.next.set(next);
        let mut at = next.checked_sub(1)?;
        // Wellen element zero selects the first change at a repeated timestamp.
        while at > 0 && times[at - 1] == times[at] {
            at -= 1;
        }
        Some(at)
    }
    pub(crate) fn number(&self, tick: u32) -> Option<u64> {
        let index = self.index(tick)?;
        u64::try_from(self.signal.data().get_value_at(index)).ok()
    }
}

pub(crate) fn bits(sig: &wellen::Signal, cycles: &[(usize, u64)]) -> Vec<bool> {
    let cursor = Cursor::new(sig);
    let mut prev = None;
    let mut bit = false;
    cycles
        .iter()
        .map(|&(t, _)| {
            let index = cursor.index(t as u32);
            if index != prev {
                bit = index.is_some_and(|i| bit_value(sig.data().get_value_at(i)));
                prev = index;
            }
            bit
        })
        .collect()
}
