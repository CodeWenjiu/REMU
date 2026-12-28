use crate::Xlen;
use nzea::{
    Circuit, Domain, Generator, Port,
    Type::{Bool, Clock, UInt},
    Value, bundle, interface, mux_1h, mux_tree, prefix_add,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MulStyle {
    Balanced,
    DeepPipe,
    Dsp,
    Iterative,
}

impl MulStyle {
    pub const fn stages(self) -> u32 {
        match self {
            Self::Balanced | Self::DeepPipe | Self::Dsp => 3,
            Self::Iterative => 0,
        }
    }

    pub const fn pipelined(self) -> bool {
        self.stages() != 0
    }
}

bundle! {
    pub(super) struct MulInput(width: u32, op_width: u32) {
        a as "opA": UInt(width),
        b as "opB": UInt(width),
        op: UInt(op_width),
    }
}

interface! {
    pub(super) struct MulIo(width: u32, op_width: u32) {
        clock: Input(Clock),
        reset_n as "resetN": Input(Bool),
        start: Input(Bool),
        kill: Input(Bool),
        input as "in": Input(MulInput::ty(width, op_width)),
        done: Output(Bool),
        data: Output(UInt(width)),
    }
}

pub struct Mul(pub Xlen, pub MulStyle);

impl Mul {
    pub fn op_width(&self) -> u32 {
        match self.0 {
            Xlen::Rv32 => 4,
            Xlen::Rv64 => 5,
        }
    }
}

fn delay<'a>(d: Domain<'a>, name: &str, data: Value<'a>) -> Value<'a> {
    let reg = d.reg(name, data.ty());
    reg.connect(data);
    reg
}

fn booth_term<'a>(c: &'a Circuit, a: Value<'a>, digit: Value<'a>) -> (Value<'a>, Value<'a>) {
    let width = a.width();
    let zero = c.uint(0, width);
    let twice = (a << 1).bits(width - 1, 0);
    let mag = mux_tree(digit, &[zero, a, a, twice, twice, a, a, zero]);
    let neg = digit.bit(2) & !(digit.bit(1) & digit.bit(0));
    (mag ^ neg.as_sint().pad(width).as_uint(), neg)
}

fn compressor<'a>(a: Value<'a>, b: Value<'a>, c: Value<'a>) -> [Value<'a>; 2] {
    let carry = (a & b) | (a & c) | (b & c);
    [a ^ b ^ c, (carry << 1).bits(a.width() - 1, 0)]
}

fn wallace_step<'a>(rows: &[Value<'a>], zero: Value<'a>) -> Vec<Value<'a>> {
    let mut next = Vec::new();
    for group in rows.chunks(3) {
        if group.len() == 1 {
            next.push(group[0]);
        } else {
            next.extend(compressor(
                group[0],
                group[1],
                *group.get(2).unwrap_or(&zero),
            ));
        }
    }
    next
}

fn booth_product<'a>(
    d: Domain<'a>,
    style: MulStyle,
    a: Value<'a>,
    booth: Value<'a>,
    pp_valid: Value<'a>,
) -> Value<'a> {
    let c = d.circuit();
    let width = a.width();
    let zero = c.uint(0, width);
    let mut rows = Vec::new();
    let mut corrections = Vec::new();
    for offset in (0..=width / 2).step_by(2) {
        let (term, neg) = booth_term(c, a, booth.bits(offset + 2, offset));
        rows.push((term << offset).bits(width - 1, 0));
        // Each inverted row needs its +1 at bit `offset`, not at bit zero.
        corrections.push(c.uint(0, 1).cat(neg));
    }
    let correction = corrections.into_iter().reduce(|lo, hi| hi.cat(lo)).unwrap();
    rows.push(correction.pad(width));
    if style == MulStyle::Balanced {
        rows = wallace_step(&wallace_step(&rows, zero), zero);
    }
    for (i, row) in rows.iter_mut().enumerate() {
        *row = delay(d, &format!("row{i}"), *row);
    }
    while rows.len() > 2 {
        rows = wallace_step(&rows, zero);
    }
    let sum = d.reg_enable("sumReg", rows[0], pp_valid);
    let carry = d.reg_enable("carryReg", rows[1], pp_valid);
    prefix_add(c, "product", sum, carry, c.uint(0, 1)).0
}

fn dsp_product<'a>(
    d: Domain<'a>,
    a: Value<'a>,
    b: Value<'a>,
    neg_a: Value<'a>,
    neg_b: Value<'a>,
) -> Value<'a> {
    let c = d.circuit();
    let width = a.width();
    let half = width / 2;
    let zero = c.uint(0, width);
    let adjust = (neg_a.mux(b, zero) + neg_b.mux(a, zero)).bits(width - 1, 0);
    let adjustment = delay(d, "adjustment", adjust);
    let correction = delay(d, "correction", (zero - adjustment).bits(width - 1, 0));
    let a = delay(d, "aReg", a).dont_touch("heldA");
    let b = delay(d, "bReg", b).dont_touch("heldB");
    let (al, ah) = (a.bits(half - 1, 0), a.bits(width - 1, half));
    let (bl, bh) = (b.bits(half - 1, 0), b.bits(width - 1, half));
    let diagonal = delay(d, "hh", ah * bh).cat(delay(d, "ll", al * bl));
    let hl = (delay(d, "hl", ah * bl) << half).pad(2 * width);
    let lh = (delay(d, "lh", al * bh) << half).pad(2 * width);
    let [s, c] = compressor(diagonal, hl, lh);
    let [sum, carry] = compressor(s, c, correction.cat(zero));
    (sum + carry).bits(2 * width - 1, 0)
}

fn iterative<'a>(
    d: Domain<'a>,
    io: MulIo<'a>,
    a: Value<'a>,
    booth: Value<'a>,
    op: Value<'a>,
) -> (Value<'a>, Value<'a>, Value<'a>) {
    let c = d.circuit();
    let width = a.width();
    let digits = width / 4 + 1;
    let count_width = digits.next_power_of_two().ilog2();
    let idle = c.uint(0, 2);
    let calc = c.uint(1, 2);
    let done = c.uint(2, 2);
    let state = d.reg_init("state", idle);
    let count = d.reg("count", UInt(count_width));
    let acc = d.reg("acc", UInt(width));
    let m = d.reg("multiplicand", a.ty());
    let shift = d.reg("boothShift", booth.ty());
    let issue = state.eq(idle) & io.start & !io.kill;
    let op_reg = d.reg_enable("opReg", op, issue);
    let running = state.eq(calc);
    let valid = state.eq(done);
    c.when(io.kill, || state.connect(idle))
        .elsewhen(issue, || {
            acc.connect(c.uint(0, width));
            m.connect(a);
            shift.connect(booth);
            count.connect(c.uint(0, count_width));
            state.connect(calc);
        })
        .elsewhen(running, || {
            let (term, neg) = booth_term(c, m, shift.bits(2, 0));
            acc.connect(prefix_add(c, "accumulate", acc, term, neg).0);
            m.connect((m << 2).bits(width - 1, 0));
            shift.connect((shift >> 2).pad(booth.width()));
            count.connect((count + c.uint(1, 1)).bits(count_width - 1, 0));
            c.when(count.eq(c.uint(u64::from(digits - 1), count_width)), || {
                state.connect(done);
            });
        })
        .elsewhen(valid, || state.connect(idle));
    (valid, acc, op_reg)
}

impl Generator for Mul {
    const NAME: &'static str = "Mul";

    fn ports(&self) -> Vec<Port<'static>> {
        MulIo::ports(self.0.width(), self.op_width())
    }

    fn architecture(&self, c: &Circuit) {
        let width = self.0.width();
        let io = MulIo::bind(c);
        let d = c.domain(io.clock, !io.reset_n);
        let MulInput { a, b, op } = MulInput::bind(io.input);
        let is = |bit: u32| op.eq(c.uint(1 << bit, self.op_width()));
        let zero = c.uint(0, 1);
        let word = if width == 64 { is(4) } else { zero };
        let signed_b = is(0) | is(1) | word;
        let neg_a = (signed_b | is(2)) & a.bit(width - 1);
        let neg_b = signed_b & b.bit(width - 1);
        let operands = || {
            let m = neg_a.cat(a).as_sint().pad(2 * width).as_uint();
            let booth = neg_b.cat(neg_b).cat(b).cat(zero);
            (m, booth)
        };
        let (valid, product, sel) = match self.1 {
            MulStyle::Iterative => {
                let (m, booth) = operands();
                iterative(d, io, m, booth, op)
            }
            MulStyle::Balanced | MulStyle::DeepPipe | MulStyle::Dsp => {
                let pp_valid = d.reg_init("ppValid", zero);
                let sc_valid = d.reg_init("scValid", zero);
                let done = d.reg_init("doneReg", zero);
                pp_valid.connect(!io.kill & io.start);
                sc_valid.connect(!io.kill & pp_valid);
                done.connect(!io.kill & sc_valid);
                let pp_op = delay(d, "ppOp", op);
                let sc_op = d.reg_enable("scOp", pp_op, pp_valid);
                let product = if self.1 == MulStyle::Dsp {
                    dsp_product(d, a, b, neg_a, neg_b)
                } else {
                    let (m, booth) = operands();
                    booth_product(d, self.1, m, booth, pp_valid)
                };
                let op_reg = d.reg_enable("opReg", sc_op, sc_valid);
                let product_reg = d.reg_enable("productReg", product, sc_valid);
                (done, product_reg, op_reg)
            }
        };
        let low = product.bits(width - 1, 0);
        let high = product.bits(2 * width - 1, width);
        let mut results = vec![low, high, high, high];
        if width == 64 {
            results.push(low.bits(31, 0).as_sint().pad(width).as_uint());
        }
        io.done.connect(valid & !io.kill);
        io.data.connect(mux_1h(c, sel, &results));
    }
}
