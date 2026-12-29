use super::long::{LongInput, LongUnitIo};
use crate::Xlen;
use nzea::{
    Circuit, Domain, Generator, Type::UInt, Value, mux_1h, mux_case, prefix_add, prefix_lt,
    prefix_sub, when,
};
use rtl_common::arith::prefix_increment;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DivStyle {
    Restoring1b,
    EarlyOut,
    Radix4,
}

pub struct Div(pub Xlen, pub DivStyle);

impl Div {
    pub fn op_width(&self) -> u32 {
        match self.0 {
            Xlen::Rv32 => 4,
            Xlen::Rv64 => 8,
        }
    }
}

fn leading_zeros<'a>(x: Value<'a>) -> Value<'a> {
    let c = x.circuit();
    let width = x.width();
    let bits = width.ilog2();
    let mut count = c.uint(u64::from(width - 1), bits);
    for i in 1..width {
        count = x.bit(i).mux(c.uint(u64::from(width - 1 - i), bits), count);
    }
    count
}

fn restoring_step<'a>(rq: Value<'a>, divisor: Value<'a>) -> Value<'a> {
    let width = divisor.width();
    let rem = rq.bits(2 * width - 2, width - 1);
    let (diff, borrow) = prefix_sub("trial", rem, divisor);
    let next = borrow.mux(rem, diff);
    next.cat(rq.bits(width - 2, 0)).cat(!borrow)
}

#[nzea::named]
fn radix4_step<'a>(
    d: Domain<'a>,
    rq: Value<'a>,
    divisor: Value<'a>,
    prepare: Value<'a>,
) -> Value<'a> {
    let c = d.circuit();
    let width = divisor.width();
    let one = divisor.pad(width + 2);
    let two = (divisor << 1).pad(width + 2);
    let triple = prefix_add("triple", one, two, c.uint(0, 1)).0;
    let three = d.reg_enable(triple, prepare);
    let trial = rq.bits(2 * width - 1, width - 2);
    let subtract = |name, multiple| {
        let (diff, borrow) = prefix_sub(name, trial, multiple);
        (!borrow, diff.bits(width - 1, 0))
    };
    let (take1, r1) = subtract("trial1", one);
    let (take2, r2) = subtract("trial2", two);
    let (take3, r3) = subtract("trial3", three);
    let rem = mux_case(
        trial.bits(width - 1, 0),
        &[(take3, r3), (take2, r2), (take1, r1)],
    );
    let digit = mux_case(
        c.uint(0, 2),
        &[
            (take3, c.uint(3, 2)),
            (take2, c.uint(2, 2)),
            (take1, c.uint(1, 2)),
        ],
    );
    rem.cat(rq.bits(width - 3, 0)).cat(digit)
}

impl Generator for Div {
    const NAME: &'static str = "Div";
    type Io<'a> = LongUnitIo<'a>;

    fn parameters(&self) -> (u32, u32) {
        (self.0.width(), self.op_width())
    }

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let width = self.0.width();
        let d = c.current_domain();
        let LongInput { a, b, op } = *io.input;
        let is = |bit: u32| op.eq_uint(1 << bit);
        let (word_signed, word) = if width == 64 {
            let signed = is(4) | is(6);
            (signed, signed | is(5) | is(7))
        } else {
            (c.uint(0, 1), c.uint(0, 1))
        };
        let signed = is(0) | is(2) | word_signed;
        let [a, b] = [a, b].map(|x| {
            if width == 64 {
                let low = x.bits(31, 0);
                let ext = word_signed.mux(low.as_sint().pad(width).as_uint(), low.pad(width));
                word.mux(ext, x)
            } else {
                x
            }
        });
        let neg_a = signed & a.bit(width - 1);
        let neg_b = signed & b.bit(width - 1);
        let dividend = neg_a.mux(prefix_increment("dividend", !a), a);
        let divisor = neg_b.mux(prefix_increment("divisor", !b), b);
        let zero = c.uint(0, width);
        let ones = !zero;
        let div_zero = b.eq(zero);
        // Scala tests XLEN overflow after extension; RV64 INT32_MIN / -1 uses the loop.
        let overflow = signed & a.eq_uint(1 << (width - 1)) & b.eq(ones);
        let special = div_zero | overflow;
        let result_op = if width == 64 {
            op.bits(3, 0) | op.bits(7, 4)
        } else {
            op
        };
        let rem_op = result_op.bits(3, 2).or_reduce();
        let special_value = div_zero.mux(rem_op.mux(a, ones), rem_op.mux(zero, a));

        let idle = c.uint(0, 2);
        let calc = c.uint(1, 2);
        let done = c.uint(2, 2);
        let prep = c.uint(3, 2);
        let state = d.reg_init(idle);
        let issue = state.eq(idle) & io.start & !io.kill;
        let prepare = state.eq(prep) & !io.kill;
        let running = state.eq(calc) & !io.kill;
        let valid = state.eq(done);
        let div_reg = d.reg_enable(divisor, issue);
        let take_quotient = d.reg_enable(result_op.bits(1, 0).or_reduce(), issue);
        let take_remainder = d.reg_enable(rem_op, issue);
        let negative = d.reg_enable(neg_a ^ (!rem_op & neg_b), issue);
        let word_result = d.reg_enable(word, issue);
        let special_reg = d.reg_enable(special, issue);
        let special_data = d.reg_enable(special_value, issue);
        let count_width = width.ilog2() + 1;
        let count = d.reg(UInt(count_width));
        let rq = d.reg(UInt(2 * width));
        let first = if self.1 == DivStyle::Restoring1b {
            calc
        } else {
            prep
        };
        when!(io.kill | valid => state.connect(idle));
        when!(issue => {
            rq.connect(zero.cat(dividend));
            count.connect(count.zero());
            state.connect(special.mux(done, first));
        });
        if self.1 != DivStyle::Restoring1b {
            when!(prepare => {
                let current = rq.bits(width - 1, 0);
                let trivial = prefix_lt("trivial", current, div_reg);
                let clz = leading_zeros(current);
                let (skip, shift) = if self.1 == DivStyle::Radix4 {
                    let pairs = clz >> 1;
                    (pairs, pairs << 1)
                } else {
                    (clz, clz)
                };
                let aligned = current.shl_fixed(shift);
                rq.connect(trivial.mux(current.cat(zero), zero.cat(aligned)));
                count.connect(skip.pad(count_width));
                state.connect(trivial.mux(done, calc));
            });
        }
        let (steps, next) = match self.1 {
            DivStyle::Restoring1b | DivStyle::EarlyOut => (width, restoring_step(rq, div_reg)),
            DivStyle::Radix4 => (width / 2, radix4_step(d, rq, div_reg, prepare)),
        };
        when!(running => {
            rq.connect(next);
            count.connect((count + c.uint(1, 1)).bits(count_width - 1, 0));
            when!(count.eq_uint(u64::from(steps - 1)) => state.connect(done));
        });

        let q = rq.bits(width - 1, 0);
        let r = rq.bits(2 * width - 1, width);
        let magnitude = mux_1h(take_remainder.cat(take_quotient), &[q, r]);
        let corrected = negative.mux(prefix_increment("negate", !magnitude), magnitude);
        let result = special_reg.mux(special_data, corrected);
        let data = if width == 64 {
            word_result.mux(result.bits(31, 0).as_sint().pad(width).as_uint(), result)
        } else {
            result
        };
        io.data.connect(data);
        io.done.connect(valid & !io.kill);
    }
}
