use crate::{Circuit, Type, Value};

#[track_caller]
pub fn mux_case<'a>(default: Value<'a>, cases: &[(Value<'a>, Value<'a>)]) -> Value<'a> {
    cases
        .iter()
        .rev()
        .fold(default, |acc, &(cond, value)| cond.mux(value, acc))
}

#[track_caller]
pub fn mux_lookup<'a>(
    key: Value<'a>,
    default: Value<'a>,
    cases: &[(Value<'a>, Value<'a>)],
) -> Value<'a> {
    cases
        .iter()
        .rev()
        .fold(default, |acc, &(tag, value)| key.eq(tag).mux(value, acc))
}

#[track_caller]
pub fn mux_tree<'a>(index: Value<'a>, values: &[Value<'a>]) -> Value<'a> {
    assert!(
        values.len().is_power_of_two(),
        "mux_tree needs a power of two inputs"
    );
    assert!(
        matches!(index.ty(), Type::UInt(_)) && index.width() >= values.len().ilog2(),
        "invalid mux_tree index"
    );
    let mut level = values.to_vec();
    for bit in 0..values.len().ilog2() {
        let sel = index.bit(bit);
        for i in 0..level.len() / 2 {
            level[i] = sel.mux(level[2 * i + 1], level[2 * i]);
        }
        level.truncate(level.len() / 2);
    }
    level[0]
}

#[track_caller]
pub fn mux_1h<'a>(c: &'a Circuit, select: Value<'a>, values: &[Value<'a>]) -> Value<'a> {
    assert!(
        !values.is_empty() && select.ty() == Type::UInt(values.len() as u32),
        "expected one select bit per input"
    );
    let width = values[0].width();
    assert!(
        values.iter().all(|v| v.ty() == Type::UInt(width)),
        "mux_1h inputs must be equal-width UInts"
    );
    let zero = c.uint(0, width);
    fn reduce<'a>(
        select: Value<'a>,
        offset: u32,
        values: &[Value<'a>],
        zero: Value<'a>,
    ) -> Value<'a> {
        if values.len() == 1 {
            return select.bit(offset).mux(values[0], zero);
        }
        let (left, right) = values.split_at(values.len() / 2);
        reduce(select, offset, left, zero) | reduce(select, offset + left.len() as u32, right, zero)
    }
    reduce(select, 0, values, zero)
}
