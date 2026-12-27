use crate::Xlen;
use nzea::{
    Circuit, Domain, Generator, Port,
    Type::{Bool, Clock, UInt},
    Value, bundle, interface, mux_1h, mux_case, prefix_add, prefix_lt, prefix_sub,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DivStyle {
    Restoring1b,
    EarlyOut,
    Radix4,
}

bundle! {
    pub(super) struct DivInput(width: u32, op_width: u32) {
        a as "opA": UInt(width),
        b as "opB": UInt(width),
        op: UInt(op_width),
    }
}

interface! {
    pub(super) struct DivIo(width: u32, op_width: u32) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        start: Input(Bool),
        kill: Input(Bool),
        input as "in": Input(DivInput::ty(width, op_width)),
        done: Output(Bool),
        data: Output(UInt(width)),
    }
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

fn negate(x: Value<'_>) -> Value<'_> {
    (-x).bits(x.width() - 1, 0)
}

fn leading_zeros<'a>(c: &'a Circuit, x: Value<'a>) -> Value<'a> {
    let width = x.width();
    let bits = width.ilog2();
    let mut count = c.uint(u64::from(width - 1), bits);
    for i in 1..width {
        count = x.bit(i).mux(c.uint(u64::from(width - 1 - i), bits), count);
    }
    count
}

fn restoring_step<'a>(c: &'a Circuit, rq: Value<'a>, divisor: Value<'a>) -> Value<'a> {
    let width = divisor.width();
    let rem = rq.bits(2 * width - 2, width - 1);
    let (diff, borrow) = prefix_sub(c, "trial", rem, divisor);
    let next = borrow.mux(rem, diff);
    next.cat(rq.bits(width - 2, 0)).cat(!borrow)
}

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
    let triple = prefix_add(c, "triple", one, two, c.uint(0, 1)).0;
    let three = d.reg_enable("div3Reg", triple, prepare);
    let trial = rq.bits(2 * width - 1, width - 2);
    let subtract = |name, multiple| {
        let (diff, borrow) = prefix_sub(c, name, trial, multiple);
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

    fn ports(&self) -> Vec<Port<'static>> {
        DivIo::ports(self.0.width(), self.op_width())
    }

    fn architecture(&self, c: &Circuit) {
        let width = self.0.width();
        let io = DivIo::bind(c);
        let d = c.domain(io.clock, !io.reset_n);
        let DivInput { a, b, op } = DivInput::bind(io.input);
        let is = |bit: u32| op.eq(c.uint(1 << bit, self.op_width()));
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
        let dividend = neg_a.mux(negate(a), a);
        let divisor = neg_b.mux(negate(b), b);
        let zero = c.uint(0, width);
        let ones = !zero;
        let div_zero = b.eq(zero);
        // Scala tests XLEN overflow after extension; RV64 INT32_MIN / -1 uses the loop.
        let overflow = signed & a.eq(c.uint(1 << (width - 1), width)) & b.eq(ones);
        let special = div_zero | overflow;
        let rem_op = if width == 64 {
            op.bits(7, 6).or_reduce() | op.bits(3, 2).or_reduce()
        } else {
            op.bits(3, 2).or_reduce()
        };
        let special_value = div_zero.mux(rem_op.mux(a, ones), rem_op.mux(zero, a));

        let idle = c.uint(0, 2);
        let calc = c.uint(1, 2);
        let done = c.uint(2, 2);
        let prep = c.uint(3, 2);
        let state = d.reg_init("state", idle);
        let issue = state.eq(idle) & io.start & !io.kill;
        let prepare = state.eq(prep) & !io.kill;
        let running = state.eq(calc) & !io.kill;
        let valid = state.eq(done);
        let div_reg = d.reg_enable("divReg", divisor, issue);
        let op_reg = d.reg_enable("opReg", op, issue);
        let quo_neg = d.reg_enable("quoNeg", neg_a ^ neg_b, issue);
        let rem_neg = d.reg_enable("remNeg", neg_a, issue);
        let special_reg = d.reg_enable("specialReg", special, issue);
        let special_data = d.reg_enable("specialValueReg", special_value, issue);
        let count_width = width.ilog2() + 1;
        let count = d.reg("count", UInt(count_width));
        let rq = d.reg("rq", UInt(2 * width));
        let first = if self.1 == DivStyle::Restoring1b {
            calc
        } else {
            prep
        };
        c.when(io.kill | valid, || state.connect(idle));
        c.when(issue, || {
            rq.connect(zero.cat(dividend));
            count.connect(c.uint(0, count_width));
            state.connect(special.mux(done, first));
        });
        if self.1 != DivStyle::Restoring1b {
            c.when(prepare, || {
                let current = rq.bits(width - 1, 0);
                let trivial = prefix_lt(c, "trivial", current, div_reg);
                let clz = leading_zeros(c, current);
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
            DivStyle::Restoring1b | DivStyle::EarlyOut => (width, restoring_step(c, rq, div_reg)),
            DivStyle::Radix4 => (width / 2, radix4_step(d, rq, div_reg, prepare)),
        };
        c.when(running, || {
            rq.connect(next);
            count.connect((count + c.uint(1, 1)).bits(count_width - 1, 0));
            c.when(count.eq(c.uint(u64::from(steps - 1), count_width)), || {
                state.connect(done);
            });
        });

        let q = rq.bits(width - 1, 0);
        let r = rq.bits(2 * width - 1, width);
        let results = [quo_neg.mux(negate(q), q), q, rem_neg.mux(negate(r), r), r];
        let select = if width == 64 {
            op_reg.bits(3, 0) | op_reg.bits(7, 4)
        } else {
            op_reg
        };
        let result = special_reg.mux(special_data, mux_1h(c, select, &results));
        let data = if width == 64 {
            let word_result = result.bits(31, 0).as_sint().pad(width).as_uint();
            op_reg.bits(7, 4).or_reduce().mux(word_result, result)
        } else {
            result
        };
        io.data.connect(data);
        io.done.connect(valid & !io.kill);
    }
}
