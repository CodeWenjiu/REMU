use crate::Xlen;
use nzea::{
    Circuit, Generator, Port,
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
        old as "csrRdata": UInt(width),
        csr_type as "csrType": UInt(CSR_WIDTH),
    }
}

interface! {
    pub(super) struct SysuIo(width: u32) {
        input as "in": Input(SysuInput::ty(width)),
        data: Output(UInt(width)),
        leaves: Output(Bool),
        write: Output(Bool),
        mret: Output(Bool),
    }
}

pub struct Sysu(pub Xlen);

impl Generator for Sysu {
    const NAME: &'static str = "Sysu";

    fn ports(&self) -> Vec<Port<'static>> {
        SysuIo::ports(self.0.width())
    }

    fn architecture(&self, c: &Circuit) {
        self.build(c, false);
    }
}

impl Sysu {
    pub(super) fn define_for<'a>(&self, c: &'a Circuit, has_f: bool) -> nzea::Definition<'a> {
        c.define(Self::NAME, &self.ports(), |child| self.build(child, has_f))
    }

    fn build(&self, c: &Circuit, has_f: bool) {
        use SysuOp::*;
        let io = SysuIo::bind(c);
        let SysuInput {
            op,
            rs1,
            old,
            csr_type,
        } = SysuInput::bind(io.input);
        let is = |kind: SysuOp| op.eq(c.uint(kind as u64, SysuOp::WIDTH));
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
            let sd = data.bits(14, 13).eq(c.uint(3, 2));
            csr_type
                .eq(c.uint(1, CSR_WIDTH))
                .mux(sd.cat(data.bits(w - 2, 0)), data)
        } else {
            data
        });
        io.leaves.connect(leaves);
        io.write
            .connect(leaves & (!(set | clear) | rs1.or_reduce()));
        io.mret.connect(is(Mret));
    }
}
