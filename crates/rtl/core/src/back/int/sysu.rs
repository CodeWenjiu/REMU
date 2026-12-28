use crate::Xlen;
use nzea::{
    Circuit, Generator,
    Type::{Bool, UInt},
    bundle, interface, mux_case,
};

pub(super) const CSR_WIDTH: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SysuOp {
    Csrrw,
    Csrrs,
    Csrrc,
    Csrrwi,
    Csrrsi,
    Csrrci,
    Ecall,
    Ebreak,
    Fence,
    Mret,
}

impl SysuOp {
    pub const WIDTH: u32 = 4;
}

bundle! {
    pub(super) struct SysuInput(width: u32) {
        op: UInt(SysuOp::WIDTH),
        rs1: UInt(width),
        old: UInt(width),
        csr_type: UInt(CSR_WIDTH),
    }
}

interface! {
    pub struct SysuIo(width: u32) {
        input: Input(SysuInput::ty(width)),
        data: Output(UInt(width)),
        leaves: Output(Bool),
        write: Output(Bool),
        mret: Output(Bool),
    }
}

pub struct Sysu(pub Xlen);

impl Generator for Sysu {
    const NAME: &'static str = "Sysu";
    type Io<'a> = SysuIo<'a>;

    fn parameters(&self) -> u32 {
        self.0.width()
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        self.build(c, io, false);
    }
}

impl Sysu {
    pub(super) fn define_for<'a>(&self, c: &'a Circuit, has_f: bool) -> nzea::Definition<'a> {
        self.define_with(c, |child, io| self.build(child, io, has_f))
    }

    fn build<'a>(&self, c: &'a Circuit, io: SysuIo<'a>, has_f: bool) {
        use SysuOp::*;
        let SysuInput {
            op,
            rs1,
            old,
            csr_type,
        } = SysuInput::bind(io.input);
        let is = |kind: SysuOp| op.eq_uint(kind as u64);
        let replace = is(Csrrw) | is(Csrrwi);
        let set = is(Csrrs) | is(Csrrsi);
        let clear = is(Csrrc) | is(Csrrci);
        let leaves = csr_type.or_reduce();
        let w = self.0.width();
        let data = mux_case(
            c.uint(0, w),
            &[(replace, rs1), (set, old | rs1), (clear, old & !rs1)],
        );
        io.data.connect(if has_f {
            let sd = data.bits(14, 13).eq_uint(3);
            csr_type.eq_uint(1).mux(sd.cat(data.bits(w - 2, 0)), data)
        } else {
            data
        });
        io.leaves.connect(leaves);
        io.write
            .connect(leaves & (!(set | clear) | rs1.or_reduce()));
        io.mret.connect(is(Mret));
    }
}
