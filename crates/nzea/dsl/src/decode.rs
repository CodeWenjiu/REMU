use crate::{Circuit, Type, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitPat {
    width: u32,
    mask: u64,
    value: u64,
}

impl BitPat {
    #[track_caller]
    pub fn new(pattern: &str) -> Self {
        let bits = pattern
            .strip_prefix('b')
            .expect("expected binary pattern starting with b");
        let mut pat = Self {
            width: 0,
            mask: 0,
            value: 0,
        };
        for bit in bits.bytes().filter(|&bit| bit != b'_') {
            assert!(pat.width < 64, "bit pattern exceeds 64 bits");
            assert!(
                matches!(bit, b'0' | b'1' | b'?'),
                "invalid bit in {pattern}"
            );
            pat.width += 1;
            pat.mask = (pat.mask << 1) | u64::from(bit != b'?');
            pat.value = (pat.value << 1) | u64::from(bit == b'1');
        }
        assert!(pat.width > 0, "empty bit pattern");
        pat
    }

    #[track_caller]
    pub fn overlaps(self, other: Self) -> bool {
        assert_eq!(self.width, other.width, "pattern width mismatch");
        (self.value ^ other.value) & self.mask & other.mask == 0
    }

    #[track_caller]
    pub fn matches<'a>(self, c: &'a Circuit, input: Value<'a>) -> Value<'a> {
        assert_eq!(input.ty(), Type::UInt(self.width), "pattern width mismatch");
        (input & c.uint(self.mask, self.width)).eq(c.uint(self.value, self.width))
    }
}

#[track_caller]
pub fn decode<'a>(
    c: &'a Circuit,
    input: Value<'a>,
    width: u32,
    default: u64,
    rows: &[(BitPat, u64)],
) -> Value<'a> {
    assert!((1..=64).contains(&width), "invalid decode output width");
    let fits = |value: u64| width == 64 || value < (1u64 << width);
    assert!(fits(default), "default does not fit decode width");
    let ty = input.ty();
    for (i, &(pat, value)) in rows.iter().enumerate() {
        assert_eq!(
            ty,
            Type::UInt(pat.width),
            "pattern width mismatch at row {i}"
        );
        assert!(fits(value), "row {i} does not fit decode width");
        for (j, &(previous, _)) in rows[..i].iter().enumerate() {
            assert!(
                !pat.overlaps(previous),
                "overlapping decode rows {j} and {i}"
            );
        }
    }
    let base = c.uint(default, width);
    if rows.is_empty() {
        return base;
    }
    let zero = c.uint(0, width);
    let terms = rows.iter().map(|&(pat, value)| {
        pat.matches(c, input)
            .mux(c.uint(value ^ default, width), zero)
    });
    base ^ terms.reduce(|a, b| a | b).unwrap()
}
