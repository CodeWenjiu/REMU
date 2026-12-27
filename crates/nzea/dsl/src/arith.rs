use crate::{Circuit, Type, Value};

fn prefix_scan<'a>(
    c: &'a Circuit,
    name: &str,
    mut generate: Value<'a>,
    mut propagate: Value<'a>,
) -> Value<'a> {
    let width = generate.width();
    let mut inverted = true;
    for level in 0..width.next_power_of_two().ilog2() {
        let distance = 1 << level;
        let shift = |x: Value<'a>, fill: bool| {
            let zeros = c.uint(0, distance);
            x.bits(width - 1 - distance, 0)
                .cat(if fill { !zeros } else { zeros })
        };
        let (g, p) = if inverted {
            (
                !(generate & (propagate | shift(generate, true))),
                !(propagate | shift(propagate, false)),
            )
        } else {
            (
                !((propagate & shift(generate, false)) | generate),
                !(propagate & shift(propagate, true)),
            )
        };
        generate = g.dont_touch(&format!("{name}G{level}"));
        propagate = p.dont_touch(&format!("{name}P{level}"));
        inverted = !inverted;
    }
    if inverted { !generate } else { generate }
}

#[track_caller]
pub fn prefix_add<'a>(
    c: &'a Circuit,
    name: &str,
    a: Value<'a>,
    b: Value<'a>,
    cin: Value<'a>,
) -> (Value<'a>, Value<'a>) {
    let width = a.width();
    assert!(width > 0 && b.width() == width && cin.width() == 1);
    let generate = !((a & b) | ((a | b) & cin.pad(width)));
    let carries = prefix_scan(c, name, generate, !(a | b));
    let inputs = if width == 1 {
        cin
    } else {
        carries.bits(width - 2, 0).cat(cin)
    };
    (a ^ b ^ inputs, carries.bit(width - 1))
}

#[track_caller]
pub fn prefix_sub<'a>(
    c: &'a Circuit,
    name: &str,
    a: Value<'a>,
    b: Value<'a>,
) -> (Value<'a>, Value<'a>) {
    let (difference, carry) = prefix_add(c, name, a, !b, c.uint(1, 1));
    (difference, !carry)
}

#[track_caller]
pub fn prefix_lt<'a>(c: &'a Circuit, name: &str, a: Value<'a>, b: Value<'a>) -> Value<'a> {
    assert!(a.width() > 0 && a.width() == b.width());
    prefix_scan(c, name, !(!a & b), a ^ b).bit(a.width() - 1)
}

#[track_caller]
pub fn sum_matches<'a>(
    name: &str,
    a: Value<'a>,
    b: Value<'a>,
    expected: Value<'a>,
    low: u32,
) -> Value<'a> {
    sum_matches_grouped(name, a, b, expected, low, |_| 6)
}

pub fn sum_matches_grouped<'a>(
    name: &str,
    a: Value<'a>,
    b: Value<'a>,
    expected: Value<'a>,
    low: u32,
    group_size: impl Fn(u32) -> u32,
) -> Value<'a> {
    let width = a.width();
    assert!(low < width, "sum comparison needs at least one bit");
    assert!(
        [a, b, expected].iter().all(|x| x.ty() == Type::UInt(width)),
        "sum comparison requires equal-width UInts"
    );
    // A candidate sum determines all incoming carries. Check adjacent carries in
    // parallel, including the carry across the discarded low bits.
    let carries = a ^ b ^ expected;
    let boundary = match low {
        0 => !carries.bit(0),
        1 => carries.bit(1).eq(a.bit(0) & b.bit(0)),
        _ => carries
            .bit(low)
            .eq(a.bits(low - 1, 0).gt(!b.bits(low - 1, 0))),
    };
    if low == width - 1 {
        return boundary;
    }
    let generated = (a & b) | ((a | b) & !expected);
    let mut hi = width - 1;
    let mut groups = Vec::new();
    while hi > low {
        let size = group_size(hi);
        assert!(size > 0, "empty carry comparison group");
        let lo = hi.saturating_sub(size - 1).max(low + 1);
        groups.push(
            carries
                .bits(hi, lo)
                .eq(generated.bits(hi - 1, lo - 1))
                .dont_touch(&format!("{name}_{hi}_{lo}")),
        );
        hi = lo - 1;
    }
    groups.into_iter().reduce(|a, b| a & b).unwrap() & boundary
}
