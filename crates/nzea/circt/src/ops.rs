use super::{Type, Value};
use std::ops::{Add, BitAnd, BitOr, BitXor, Div, Mul, Neg, Not, Rem, Shl, Shr, Sub};

macro_rules! binary {
    ($trait:ident, $method:ident, $op:literal) => {
        impl $trait for Value<'_> {
            type Output = Self;

            #[track_caller]
            fn $method(self, rhs: Self) -> Self {
                self.binary($op, rhs)
            }
        }
    };
}

binary!(Add, add, "firrtl.add");
binary!(Sub, sub, "firrtl.sub");
binary!(Mul, mul, "firrtl.mul");
binary!(Div, div, "firrtl.div");
binary!(Rem, rem, "firrtl.rem");
binary!(BitAnd, bitand, "firrtl.and");
binary!(BitOr, bitor, "firrtl.or");
binary!(BitXor, bitxor, "firrtl.xor");

impl Not for Value<'_> {
    type Output = Self;

    #[track_caller]
    fn not(self) -> Self {
        self.expr("firrtl.not", [self], &[])
    }
}

impl Neg for Value<'_> {
    type Output = Self;

    #[track_caller]
    fn neg(self) -> Self {
        self.expr("firrtl.neg", [self], &[])
    }
}

impl Shl<u32> for Value<'_> {
    type Output = Self;

    #[track_caller]
    fn shl(self, amount: u32) -> Self {
        assert!(
            amount <= i32::MAX as u32 - self.width(),
            "shifted width exceeds i32"
        );
        self.expr("firrtl.shl", [self], &[("amount", amount)])
    }
}

impl Shr<u32> for Value<'_> {
    type Output = Self;

    #[track_caller]
    fn shr(self, amount: u32) -> Self {
        self.expr("firrtl.shr", [self], &[("amount", amount)])
    }
}

impl Shl for Value<'_> {
    type Output = Self;

    #[track_caller]
    fn shl(self, amount: Self) -> Self {
        let bits = amount.width();
        assert!(
            bits < 32 && self.width() <= (1u32 << 31) - (1u32 << bits),
            "dynamic left shift exceeds i32 width; use shl_fixed or narrow the amount"
        );
        self.shift("firrtl.dshl", amount)
    }
}

impl Shr for Value<'_> {
    type Output = Self;

    #[track_caller]
    fn shr(self, amount: Self) -> Self {
        self.shift("firrtl.dshr", amount)
    }
}

impl Value<'_> {
    #[track_caller]
    fn shift(self, name: &str, amount: Self) -> Self {
        assert!(
            matches!(amount.ty(), Type::UInt(_)),
            "shift amount must be unsigned"
        );
        self.expr(name, [self, amount], &[])
    }

    #[track_caller]
    pub fn shl_fixed(self, amount: Self) -> Self {
        self.shift("firrtl.dshlw", amount)
    }

    #[track_caller]
    pub fn pad(self, width: u32) -> Self {
        self.expr("firrtl.pad", [self], &[("amount", width)])
    }

    #[track_caller]
    fn expr<const N: usize>(self, name: &str, args: [Self; N], params: &[(&str, u32)]) -> Self {
        for value in args {
            self.circuit.check(value);
            assert!(
                matches!(value.ty(), Type::UInt(_) | Type::SInt(_)),
                "{name} requires integer operands, got {:?}",
                value.ty()
            );
        }
        let raw =
            self.circuit
                .module
                .expr(self.circuit.current(), name, &args.map(|v| v.raw), params);
        self.circuit.value(raw)
    }

    #[track_caller]
    fn binary(self, name: &str, rhs: Self) -> Self {
        assert!(
            matches!(
                (self.ty(), rhs.ty()),
                (Type::UInt(_), Type::UInt(_)) | (Type::SInt(_), Type::SInt(_))
            ),
            "{name} requires integers of the same signedness"
        );
        self.expr(name, [self, rhs], &[])
    }

    #[track_caller]
    pub fn eq(self, rhs: Self) -> Self {
        self.binary("firrtl.eq", rhs)
    }
    #[track_caller]
    pub fn neq(self, rhs: Self) -> Self {
        self.binary("firrtl.neq", rhs)
    }
    #[track_caller]
    pub fn lt(self, rhs: Self) -> Self {
        self.binary("firrtl.lt", rhs)
    }
    #[track_caller]
    pub fn leq(self, rhs: Self) -> Self {
        self.binary("firrtl.leq", rhs)
    }
    #[track_caller]
    pub fn gt(self, rhs: Self) -> Self {
        self.binary("firrtl.gt", rhs)
    }
    #[track_caller]
    pub fn geq(self, rhs: Self) -> Self {
        self.binary("firrtl.geq", rhs)
    }

    #[track_caller]
    pub fn mux(self, yes: Self, no: Self) -> Self {
        assert_eq!(self.ty(), Type::UInt(1), "mux requires a Bool");
        for operand in [self, yes, no] {
            self.circuit.check(operand);
        }
        self.circuit.value(self.circuit.module.mux(
            self.circuit.current(),
            self.raw,
            yes.raw,
            no.raw,
        ))
    }

    #[track_caller]
    pub fn cat(self, low: Self) -> Self {
        self.expr("firrtl.cat", [self, low], &[])
    }

    #[track_caller]
    pub fn bits(self, hi: u32, lo: u32) -> Self {
        assert!(
            lo <= hi && hi < self.width(),
            "invalid slice [{hi}:{lo}] of {:?}",
            self.ty()
        );
        self.expr("firrtl.bits", [self], &[("hi", hi), ("lo", lo)])
    }

    #[track_caller]
    pub fn bit(self, index: u32) -> Self {
        self.bits(index, index)
    }
    #[track_caller]
    pub fn as_async_reset(self) -> Self {
        assert_eq!(self.ty(), Type::UInt(1), "async reset requires a Bool");
        self.expr("firrtl.asAsyncReset", [self], &[])
    }
    #[track_caller]
    pub fn as_uint(self) -> Self {
        self.expr("firrtl.asUInt", [self], &[])
    }
    #[track_caller]
    pub fn as_sint(self) -> Self {
        self.expr("firrtl.asSInt", [self], &[])
    }
    #[track_caller]
    pub fn and_reduce(self) -> Self {
        self.expr("firrtl.andr", [self], &[])
    }
    #[track_caller]
    pub fn or_reduce(self) -> Self {
        self.expr("firrtl.orr", [self], &[])
    }
    #[track_caller]
    pub fn xor_reduce(self) -> Self {
        self.expr("firrtl.xorr", [self], &[])
    }
}
