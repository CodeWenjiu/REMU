use crate::back::int::AluStyle;
use nzea::{Circuit, Value, sum_matches_grouped};
use rtl_common::fabric::AddrRange;

const OFFSET_BITS: u32 = 12;

fn blocks(mut start: u64, mut size: u64) -> impl Iterator<Item = (u64, u32)> {
    std::iter::from_fn(move || {
        if size == 0 {
            return None;
        }
        let low = start.trailing_zeros().min(size.ilog2());
        let target = start;
        size -= 1 << low;
        start = start.wrapping_add(1 << low);
        Some((target, low))
    })
}

fn carry_into<'a>(c: &'a Circuit, x: Value<'a>, y: Value<'a>, low: u32) -> Value<'a> {
    let group = |start, end, carry_in| {
        if end - start > 9 {
            let a = x.bits(end - 1, start);
            let b = !y.bits(end - 1, start);
            return if carry_in { a.geq(b) } else { a.gt(b) };
        }
        (start..end)
            .step_by(3)
            .fold(c.uint(u64::from(carry_in), 1), |carry, lo| {
                let hi = (lo + 3).min(end) - 1;
                let a = x.bits(hi, lo);
                let b = !y.bits(hi, lo);
                let generate = a.gt(b).dont_touch("mmioGenerate");
                let propagate = a.eq(b).dont_touch("mmioPropagate");
                generate | (propagate & carry)
            })
    };
    if low <= 9 {
        group(0, low, false)
    } else {
        let split = low / 2;
        group(0, split, false).mux(
            group(split, low, true).dont_touch("mmioWithCarry"),
            group(split, low, false).dont_touch("mmioWithoutCarry"),
        )
    }
}

pub(super) fn decode<'a>(
    c: &'a Circuit,
    x: Value<'a>,
    y: Value<'a>,
    addr: Value<'a>,
    ranges: &[AddrRange],
    alu: AluStyle,
) -> Value<'a> {
    let width = x.width();
    let carry = alu == AluStyle::Carry;
    let zero = c.uint(0, 1);
    // A LUT6 fits two independent carry checks or four sharing the offset sign.
    let group = |hi| {
        if !carry {
            6
        } else if hi >= OFFSET_BITS + 3 {
            4
        } else {
            2
        }
    };
    let window = |range: &AddrRange| {
        let low = (range.base() | range.size()).trailing_zeros();
        if !carry || low < 6 || low >= width {
            return blocks(range.base(), range.size()).fold(zero, |hit, (target, skip)| {
                if skip >= width {
                    return c.uint(1, 1);
                }
                hit | sum_matches_grouped(
                    &format!("mmio_{target:x}"),
                    x,
                    y,
                    c.uint(target, width),
                    skip,
                    group,
                )
            });
        }
        let incoming = carry_into(c, x, y, low);
        let a = x.bits(width - 1, low);
        let b = y.bits(width - 1, low);
        let bits = width - low;
        let mask = u64::MAX >> (64 - bits);
        let first = range.base() >> low;
        let count = range.size() >> low;
        let before = first.wrapping_sub(1) & mask;
        if low >= OFFSET_BITS {
            // With a sign-extended displacement the page delta is carry minus sign.
            let pages = |page: Value<'a>, start| {
                blocks(start & mask, count).fold(zero, |hit, (target, skip)| {
                    if skip >= bits {
                        return c.uint(1, 1);
                    }
                    hit | page
                        .bits(bits - 1, skip)
                        .eq(c.uint((target & mask) >> skip, bits - skip))
                })
            };
            let same = pages(a, first);
            let sign = b.bit(0);
            let near = incoming.mux(
                sign.mux(same, pages(a, before)),
                sign.mux(pages(a, first + 1), same),
            );
            let uniform = b.eq(sign.as_sint().pad(bits).as_uint());
            uniform.mux(near, pages(addr.bits(width - 1, low), first))
        } else {
            let hit = |target, skip| {
                sum_matches_grouped("mmioUpper", a, b, c.uint(target, bits), skip, |hi| {
                    group(hi + low)
                })
            };
            let inner =
                blocks(first, count - 1).fold(zero, |acc, (target, skip)| acc | hit(target, skip));
            let last = first + count - 1;
            inner
                | incoming.mux(
                    hit(before, 0).dont_touch("mmioBefore"),
                    hit(last, 0).dont_touch("mmioEnd"),
                )
        }
    };
    ranges.iter().map(window).fold(zero, |a, b| a | b)
}
