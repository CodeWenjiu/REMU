use crate::Xlen;
use nzea::{
    Circuit, Generator, Type::UInt, Value, bundle, interface, mux_1h, mux_tree, prefix_add,
    prefix_lt,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AluStyle {
    Compact,
    Carry,
    Fast,
}

bundle! {
    pub(super) struct AluInput(width: u32, op_width: u32) {
        op: UInt(op_width),
        a: UInt(width),
        b: UInt(width),
    }
}

interface! {
    pub struct AluIo(width: u32, op_width: u32) {
        input: Input(AluInput::ty(width, op_width)),
        data: Output(UInt(width)),
        sum: Output(UInt(width)),
    }
}

fn reverse(x: Value<'_>) -> Value<'_> {
    (1..x.width()).fold(x.bit(0), |acc, i| acc.cat(x.bit(i)))
}

fn replicate(bit: Value<'_>, count: u32) -> Value<'_> {
    bit.as_sint().pad(count).as_uint()
}

fn shift_right<'a>(source: Value<'a>, amount: Value<'a>, arith: Value<'a>) -> Value<'a> {
    let msb = source.width() - 1;
    let sign = arith & source.bit(msb);
    (sign.cat(source).as_sint() >> amount).bits(msb, 0)
}

fn sign_extend_word(v: Value<'_>, width: u32) -> Value<'_> {
    replicate(v.bit(31), width - 32).cat(v.bits(31, 0))
}

fn sign_mask(i: u32, width: u32) -> u64 {
    if i == 0 {
        0
    } else {
        (((1u128 << i) - 1) << (width - i)) as u64
    }
}

fn word_sign_mask(i: u32) -> u64 {
    if i == 0 || i >= 32 {
        0
    } else {
        (((1u128 << i) - 1) << (32 - i)) as u64
    }
}

pub struct Alu(pub Xlen);

impl Alu {
    pub fn op_width(&self) -> u32 {
        match self.0 {
            Xlen::Rv32 => 10,
            Xlen::Rv64 => 15,
        }
    }

    pub fn with_style(self, style: AluStyle) -> impl for<'a> Generator<Io<'a> = AluIo<'a>> {
        AluWithStyle {
            xlen: self.0,
            style,
        }
    }
}

struct AluWithStyle {
    xlen: Xlen,
    style: AluStyle,
}

impl Generator for AluWithStyle {
    const NAME: &'static str = "Alu";
    type Io<'a> = AluIo<'a>;

    fn parameters(&self) -> (u32, u32) {
        (self.xlen.width(), Alu(self.xlen).op_width())
    }

    fn architecture<'a>(&self, _c: &'a Circuit, io: Self::Io<'a>) {
        match self.style {
            AluStyle::Carry => carry(io, self.xlen),
            style => generic(io, self.xlen, style),
        }
    }
}

impl Generator for Alu {
    const NAME: &'static str = "Alu";
    type Io<'a> = AluIo<'a>;

    fn parameters(&self) -> (u32, u32) {
        (self.0.width(), self.op_width())
    }

    fn architecture<'a>(&self, _c: &'a Circuit, io: Self::Io<'a>) {
        carry(io, self.0);
    }
}

fn carry<'a>(io: AluIo<'a>, xlen: Xlen) {
    let width = xlen.width();
    let AluInput { op, a, b } = AluInput::bind(io.input);
    let sum = if width == 32 {
        let lo = (a.bits(15, 0) + b.bits(15, 0)).node("lo");
        let x = a.bits(31, 16);
        let y = b.bits(31, 16);
        let hi = lo.bit(16).mux(x - !y, x + y);
        hi.bits(15, 0).cat(lo.bits(15, 0))
    } else {
        (a + b).bits(width - 1, 0)
    };
    let diff = (a - b).node("diff");
    let sub = diff.bits(width - 1, 0);
    let borrow = diff.bit(width);
    let sign = a.bit(width - 1);
    let lt = (sign ^ b.bit(width - 1)).mux(sign, borrow);
    let (logic, sll, sr) = if width == 64 {
        let word = op.bits(14, 10).or_reduce();
        let left = op.bit(5) | op.bit(12);
        let arith = op.bit(7) | op.bit(14);
        let lo = a.bits(31, 0);
        let logic = word.mux(lo.pad(64), a);
        let right = (word & arith).mux(lo.as_sint().pad(64).as_uint(), logic);
        let source = left.mux(reverse(logic), right);
        let amount = word.mux(b.bits(4, 0).pad(6), b.bits(5, 0));
        let sr = shift_right(source, amount, !left & arith);
        (logic, reverse(sr), sr)
    } else {
        let amount = b.bits(4, 0);
        let sll = a.shl_fixed(amount);
        let right = shift_right(a, amount, op.bit(7));
        // Carry exposes the reversed left result on the shared right path for multi-hot ops.
        (a, sll, op.bit(5).mux(reverse(sll), right))
    };
    let arithmetic = mux_1h(op.bits(1, 0), &[sum, sub]);
    let bitwise = mux_1h(op.bits(4, 2), &[logic & b, logic | b, logic ^ b]);
    let compare = mux_1h(op.bits(9, 8), &[lt.pad(width), borrow.pad(width)]);
    let shifts = mux_1h(op.bits(7, 5), &[sll, sr, sr]);
    let data = if width == 32 {
        arithmetic | (bitwise | compare).dont_touch("logicCmp") | shifts
    } else {
        let words = [sum, sub, sll, sr, sr].map(|v| v.bits(31, 0).as_sint().pad(width).as_uint());
        arithmetic | bitwise | compare | shifts | mux_1h(op.bits(14, 10), &words)
    };
    io.data.connect(data);
    io.sum.connect(sum);
}

fn generic<'a>(io: AluIo<'a>, xlen: Xlen, style: AluStyle) {
    let c = io.input.circuit();
    let width = xlen.width();
    let AluInput { op, a, b } = AluInput::bind(io.input);
    let op_width = Alu(xlen).op_width();
    let has_word = width == 64;
    let word_sel = if has_word {
        op.bits(op_width - 1, 10).or_reduce()
    } else {
        c.uint(0, 1)
    };
    let shamt_width = width.ilog2();
    let shamt_full = b.bits(shamt_width - 1, 0);
    let shamt = if has_word {
        word_sel.mux(b.bits(4, 0).pad(shamt_width), shamt_full)
    } else {
        shamt_full
    };
    let a_bits = if has_word {
        word_sel.mux(a.bits(31, 0).pad(width), a)
    } else {
        a
    };
    let sign_fill = replicate(a.bit(width - 1), width);
    let sign_diff = a.bit(width - 1) ^ b.bit(width - 1);

    let (add, sub, sll, srl, sra, slt, sltu) = match style {
        AluStyle::Compact => {
            let is_sll = op.bit(5) | if has_word { op.bit(12) } else { c.uint(0, 1) };
            let is_sra = op.bit(7) | if has_word { op.bit(14) } else { c.uint(0, 1) };
            let shift_sign = if has_word {
                word_sel.mux(a.bit(31), a.bit(width - 1))
            } else {
                a.bit(width - 1)
            };
            let fill_bit = !is_sll & is_sra & shift_sign;
            let shift_right_src = if has_word {
                let word_shift = replicate(is_sra & a.bit(31), width - 32).cat(a.bits(31, 0));
                word_sel.mux(word_shift, a)
            } else {
                a
            };
            let shift_in = is_sll.mux(reverse(a_bits), shift_right_src);
            let shifted = (0..shamt_width).fold(shift_in, |cur, stage| {
                let dist = 1u32 << stage;
                let next = replicate(fill_bit, dist).cat(cur.bits(width - 1, dist));
                shamt.bit(stage).mux(next, cur)
            });
            let sll = reverse(shifted);
            let sr = shifted;
            let is_sub = op.bit(1) | if has_word { op.bit(11) } else { c.uint(0, 1) };
            let is_cmp = op.bit(8) | op.bit(9);
            let do_sub = is_sub | is_cmp;
            let b_eff = do_sub.mux(!b, b);
            let (add_sub, carry_out) = prefix_add("compact", a, b_eff, do_sub);
            let unsigned_lt = !carry_out;
            let sltu = unsigned_lt.pad(width);
            let slt = sign_diff.mux(a.bit(width - 1), unsigned_lt).pad(width);
            (add_sub, add_sub, sll, sr, sr, slt, sltu)
        }
        AluStyle::Fast => {
            let sll_values: Vec<_> = (0..width)
                .map(|i| (a_bits << i).bits(width - 1, 0))
                .collect();
            let sll = mux_tree(shamt, &sll_values);
            let srl_values: Vec<_> = (0..width).map(|i| (a_bits >> i).pad(width)).collect();
            let srl = mux_tree(shamt, &srl_values);
            let word_fill = replicate(a.bit(31), width);
            let sra_values: Vec<_> = (0..width)
                .map(|i| {
                    let full = c.uint(sign_mask(i, width), width) & sign_fill;
                    let fill = if has_word {
                        let word = c.uint(word_sign_mask(i), width) & word_fill;
                        word_sel.mux(word, full)
                    } else {
                        full
                    };
                    (a_bits >> i).pad(width) | fill
                })
                .collect();
            let sra = mux_tree(shamt, &sra_values);
            let add = prefix_add("fastAdd", a, b, c.uint(0, 1)).0;
            let sub = prefix_add("fastSub", a, !b, c.uint(1, 1)).0;
            let sltu = prefix_lt("fastSltu", a, b).pad(width);
            let slt_bits = sign_diff.mux(a_bits.bit(width - 1), prefix_lt("fastSlt", a_bits, b));
            let slt = slt_bits.pad(width);
            (add, sub, sll, srl, sra, slt, sltu)
        }
        AluStyle::Carry => unreachable!(),
    };

    let mut values = vec![
        add,
        sub,
        a_bits & b,
        a_bits | b,
        a_bits ^ b,
        sll,
        srl,
        sra,
        slt,
        sltu,
    ];
    if has_word {
        for v in [add, sub, sll, srl, sra] {
            values.push(sign_extend_word(v, width));
        }
    }
    io.data.connect(mux_1h(op, &values));
    io.sum.connect(add);
}
