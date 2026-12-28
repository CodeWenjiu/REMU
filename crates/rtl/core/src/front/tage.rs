use super::{reg_next, reg_next_init};
use crate::{BpuConfig, Direction, TaggedTable};
use nzea::{
    Domain,
    Type::{Bool, UInt},
    Value, mux_case,
};

pub(super) struct Inputs<'a> {
    pub lookup: Value<'a>,
    pub history: Value<'a>,
    pub base: Value<'a>,
    pub resolve: Value<'a>,
    pub pc: Value<'a>,
    pub outcome: Value<'a>,
    pub count: Value<'a>,
    pub training: Value<'a>,
    pub reset_n: Value<'a>,
}

struct BankResult<'a> {
    hit: Value<'a>,
    prediction: Value<'a>,
    candidate: Value<'a>,
    allocate: Value<'a>,
    age: Value<'a>,
}

fn fold<'a>(value: Value<'a>, length: u32, bits: u32) -> Value<'a> {
    assert!(
        length > 0 && bits > 0,
        "fold requires a positive length and width"
    );
    let mut result = None;
    let mut lo = 0u32;
    while lo < length {
        let n = (length - lo).min(bits);
        let part = value.bits(lo + n - 1, lo);
        let piece = if n == bits { part } else { part.pad(bits) };
        result = Some(match result {
            Some(acc) => acc ^ piece,
            None => piece,
        });
        lo += bits;
    }
    result.expect("fold requires at least one chunk")
}

pub(super) fn index<'a>(pc: Value<'a>, history: Value<'a>, length: u32, bits: u32) -> Value<'a> {
    pc.bits(bits + 1, 2) ^ fold(history, length, bits)
}

fn stage<'a>(domain: Domain<'a>, pipelined: bool, name: &str, value: Value<'a>) -> Value<'a> {
    if pipelined {
        reg_next(domain, name, value)
    } else {
        value
    }
}

pub(super) fn predict<'a>(
    domain: Domain<'a>,
    cfg: BpuConfig,
    io: Inputs<'a>,
) -> (Value<'a>, Value<'a>) {
    let c = domain.circuit();
    let (tables, counter_bits, useful_bits) = match cfg.direction {
        Direction::Tage {
            tables,
            counter_bits,
            useful_bits,
        } => (tables, counter_bits, useful_bits),
        _ => panic!("tage predictor requires a Tage direction"),
    };
    let pipelined = cfg.pipelined;
    let width = io.pc.width();
    let h = io.history.width();
    let zero = c.uint(0, 1);
    let one = c.uint(1, 1);

    let train = if pipelined {
        reg_next_init(domain, "tageTrain", zero, io.resolve)
    } else {
        io.resolve
    };
    let taken = stage(domain, pipelined, "tageTaken", io.outcome);
    let saved = io.training;
    let saved_history = saved.bits(h - 1, 0);
    let banks: Vec<TaggedTable> = tables.into_iter().flatten().collect();
    let hits: Vec<Value<'a>> = banks
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let bit = saved.bit(h + 2 * i as u32);
            stage(domain, pipelined, &format!("tageHit{i}"), bit)
        })
        .collect();
    let predictions: Vec<Value<'a>> = banks
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let bit = saved.bit(h + 2 * i as u32 + 1);
            stage(domain, pipelined, &format!("tagePrediction{i}"), bit)
        })
        .collect();
    let base_taken = stage(domain, pipelined, "tageBaseTaken", io.count.bit(1));
    let prior = |end: usize| -> Value<'a> {
        let cases: Vec<_> = (0..end).rev().map(|i| (hits[i], predictions[i])).collect();
        mux_case(base_taken, &cases)
    };
    let wrong = prior(banks.len()) ^ taken;
    let adjust = |value: Value<'a>, up: Value<'a>, bits: u32| -> Value<'a> {
        let max = c.uint((1u64 << bits) - 1, bits);
        let zero_bits = c.uint(0, bits);
        let one_bits = c.uint(1, bits);
        let higher = value
            .eq(max)
            .mux(value, (value + one_bits).bits(bits - 1, 0));
        let lower = value
            .eq(zero_bits)
            .mux(value, (value - one_bits).bits(bits - 1, 0));
        up.mux(higher, lower)
    };

    let mut results: Vec<BankResult<'a>> = Vec::with_capacity(banks.len());
    for (i, &bank) in banks.iter().enumerate() {
        let n = bank.entries.ilog2();
        let t = bank.tag;
        let tag = |address: Value<'a>, past: Value<'a>| -> Value<'a> {
            let key = fold(address.bits(width - 1, 2), width - 2, t);
            let mix = fold(past, bank.history, t);
            let rotate = mix.bits(t - 2, 0).cat(mix.bit(t - 1));
            key ^ rotate
        };
        let read = index(io.lookup, io.history, bank.history, n);
        let address = index(io.pc, saved_history, bank.history, n);
        let write = stage(domain, pipelined, &format!("tageWrite{i}"), address);
        let valid = domain.reg(&format!("tageValid{i}"), Bool.vector(bank.entries));
        let entry_bits = t + counter_bits + useful_bits;
        let rows = domain.reg(
            &format!("tageRows{i}"),
            UInt(entry_bits).vector(bank.entries),
        );
        let pending = c.wire(&format!("tagePending{i}"), Bool);
        let payload = c.wire(&format!("tagePayload{i}"), UInt(entry_bits));
        // Keep the write fanout off allocation. Both read ports must see the deferred write.
        let commit = if pipelined {
            reg_next_init(domain, &format!("tageCommit{i}"), zero, pending)
        } else {
            pending
        };
        let destination = stage(domain, pipelined, &format!("tageDestination{i}"), write);
        let data = stage(domain, pipelined, &format!("tageData{i}"), payload);
        let read_row = |slot: Value<'a>| -> (Value<'a>, Value<'a>) {
            let value = rows.at(slot);
            let live = valid.at(slot);
            if pipelined {
                let forward = commit & slot.eq(destination);
                (forward.mux(data, value), forward | live)
            } else {
                (value, live)
            }
        };
        let (prediction_row, valid_row) = read_row(read);
        let row = reg_next(domain, &format!("tageRow{i}"), prediction_row);
        let hit_valid = reg_next_init(domain, &format!("tageHitValid{i}"), zero, valid_row);
        let delayed_tag = reg_next(
            domain,
            &format!("tageLookupTag{i}"),
            tag(io.lookup, io.history),
        );
        let tag_bits = row
            .bits(entry_bits - 1, counter_bits + useful_bits)
            .eq(delayed_tag);
        let hit = hit_valid & tag_bits;
        let prediction = row.bit(counter_bits + useful_bits - 1);
        let (raw, live) = read_row(address);
        // Read-first storage would lose the preceding update on consecutive writes to the same row.
        let new_tag = stage(
            domain,
            pipelined,
            &format!("tageNewTag{i}"),
            tag(io.pc, saved_history),
        );
        let matches = |value: Value<'a>| -> Value<'a> {
            value
                .bits(entry_bits - 1, counter_bits + useful_bits)
                .eq(new_tag)
        };
        let (prior_row, present, matched) = if pipelined {
            let bypass = reg_next_init(
                domain,
                &format!("tageBypass{i}"),
                zero,
                pending & address.eq(write),
            );
            let memory = reg_next(domain, &format!("tageMemory{i}"), raw);
            let equal = bypass.mux(
                matches(data).dont_touch(&format!("tageMatchData{i}")),
                matches(memory).dont_touch(&format!("tageMatchMemory{i}")),
            );
            let live_delayed = reg_next_init(domain, &format!("tageLive{i}"), zero, live);
            (bypass.mux(data, memory), bypass | live_delayed, equal)
        } else {
            (raw, live, matches(raw))
        };
        let old = prior_row;
        let stored = old.bits(entry_bits - 1, counter_bits + useful_bits);
        let bias = old.bits(counter_bits + useful_bits - 1, useful_bits);
        let useful = old.bits(useful_bits - 1, 0);
        let same = present & matched;
        let longer = hits.iter().skip(i + 1).fold(zero, |acc, &hit| acc | hit);
        let provider = hits[i] & !longer;
        let eligible = !hits[i] & !longer & !same;
        let free = !present | useful.eq(c.uint(0, useful_bits));
        let candidate = eligible & free;
        let allocate = c.wire(&format!("tageAllocate{i}"), Bool);
        let age = c.wire(&format!("tageAge{i}"), Bool);
        let correct = !(predictions[i] ^ taken);
        let differs = predictions[i] ^ prior(i);
        let trained = adjust(bias, taken, counter_bits);
        let strength = differs.mux(adjust(useful, correct, useful_bits), useful);
        let high = 1u64 << (counter_bits - 1);
        let fresh = taken.mux(c.uint(high, counter_bits), c.uint(high - 1, counter_bits));
        let install = new_tag.cat(fresh).cat(c.uint(0, useful_bits));
        let updated = stored.cat(trained).cat(strength);
        let aged = stored
            .cat(bias)
            .cat((useful - c.uint(1, useful_bits)).bits(useful_bits - 1, 0));
        // A replacement between lookup and resolution must not receive the old provider's update.
        let update = train & provider & same;
        pending.connect(allocate | update | (age & eligible & !free));
        payload.connect(mux_case(aged, &[(allocate, install), (update, updated)]));
        c.when(commit, || {
            rows.at(destination).connect(data);
            valid.at(destination).connect(one);
        });
        c.when(!io.reset_n, || {
            for j in 0..bank.entries {
                valid.index(j).connect(zero);
            }
        });
        results.push(BankResult {
            hit,
            prediction,
            candidate,
            allocate,
            age,
        });
    }

    let miss = train & wrong;
    let blocked = !results
        .iter()
        .map(|result| result.candidate)
        .fold(zero, |acc, candidate| acc | candidate);
    for (i, result) in results.iter().enumerate() {
        let earlier = results
            .iter()
            .take(i)
            .map(|result| result.candidate)
            .fold(zero, |acc, candidate| acc | candidate);
        result.allocate.connect(miss & result.candidate & !earlier);
        result.age.connect(miss & blocked);
    }
    let history_delayed = reg_next_init(domain, "tageHistory", c.uint(0, h), io.history);
    let mut evidence = history_delayed;
    for result in &results {
        evidence = result.prediction.cat(result.hit).cat(evidence);
    }
    let cases: Vec<_> = results
        .iter()
        .rev()
        .map(|result| (result.hit, result.prediction))
        .collect();
    (mux_case(io.base, &cases), evidence)
}
