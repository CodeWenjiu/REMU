use nzea::{Circuit, Value};

#[track_caller]
pub fn ceil_log2(value: u32) -> u32 {
    assert!(value >= 1, "ceil_log2 expects a positive value");
    u32::BITS - (value - 1).leading_zeros()
}

#[track_caller]
pub fn add_wrap<'a>(a: Value<'a>, b: Value<'a>, width: u32) -> Value<'a> {
    (a + b).bits(width - 1, 0)
}

// Constant +1 as an AND-prefix: the carry into bit j is x[j-1] & ... & x[0].
pub fn prefix_increment<'a>(name: &str, x: Value<'a>) -> Value<'a> {
    let c = x.circuit();
    let width = x.width();
    assert!(width >= 2, "increment needs width >= 2");
    let mut scan = x;
    let mut distance = 1;
    let mut level = 0;
    while distance < width {
        let previous = scan.bits(width - 1 - distance, 0).cat(!c.uint(0, distance));
        scan = (scan & previous).dont_touch(&format!("{name}Scan{level}"));
        distance <<= 1;
        level += 1;
    }
    x ^ scan.bits(width - 2, 0).cat(c.uint(1, 1))
}

#[track_caller]
pub fn sub_wrap<'a>(a: Value<'a>, b: Value<'a>, width: u32) -> Value<'a> {
    (a - b).bits(width - 1, 0)
}

pub fn mask(width: u32) -> u64 {
    if width >= 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    }
}

#[track_caller]
pub fn const_uint<'a>(c: &'a Circuit, value: u64, width: u32) -> Value<'a> {
    assert!(
        (1..=64).contains(&width),
        "constant width must be in 1..=64, got {width}"
    );
    let value = value & mask(width);
    if width == 64 && value == u64::MAX {
        !c.uint(0, 64)
    } else {
        c.uint(value, width)
    }
}
