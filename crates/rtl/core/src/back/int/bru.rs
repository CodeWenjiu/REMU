use crate::Xlen;
use nzea::{
    Circuit, Generator, Port,
    Type::{Bool, UInt},
    bundle, interface, one_hot, sum_matches,
};

one_hot! {
    pub enum BruOp { Jalr, Jal, Beq, Bne, Blt, Bge, Bltu, Bgeu }
}

bundle! {
    pub(super) struct BruInput(width: u32) {
        op: UInt(BruOp::WIDTH),
        base: UInt(width),
        offset: UInt(width),
        rs1: UInt(width),
        rs2: UInt(width),
        predicted as "predNextPc": UInt(width),
        fall_through as "fallThrough": UInt(width),
        fall_mismatch as "fallMismatch": Bool,
        jalr_sum as "jalrSum": UInt(width),
    }
}

interface! {
    pub(super) struct BruIo(width: u32) {
        input as "in": Input(BruInput::ty(width)),
        taken: Output(Bool),
        mispredict: Output(Bool),
        next_pc as "nextPc": Output(UInt(width)),
        target: Output(UInt(width)),
    }
}

pub struct Bru(pub Xlen);

impl Generator for Bru {
    const NAME: &'static str = "Bru";

    fn ports(&self) -> Vec<Port<'static>> {
        BruIo::ports(self.0.width())
    }

    fn architecture(&self, c: &Circuit) {
        use BruOp::*;
        let width = self.0.width();
        let io = BruIo::bind(c);
        let BruInput {
            op,
            base,
            offset,
            rs1,
            rs2,
            predicted,
            fall_through,
            fall_mismatch,
            jalr_sum,
        } = BruInput::bind(io.input);
        let jalr = Jalr.is_set(op);
        let pc_sum = (base + offset).bits(width - 1, 0).node("pcSum");
        let raw = jalr.mux(jalr_sum, pc_sum);
        let target = raw.bits(width - 1, 1).cat(c.uint(0, 1));
        let sign_diff = rs1.bit(width - 1) ^ rs2.bit(width - 1);
        let jump = jalr | Jal.is_set(op);
        let lt = Blt.is_set(op);
        let ge = Bge.is_set(op);
        let on_less = jump | Bltu.is_set(op) | sign_diff.mux(ge, lt);
        let on_ge = jump | Bgeu.is_set(op) | sign_diff.mux(lt, ge);
        let equality = rs1.eq(rs2).mux(Beq.is_set(op), Bne.is_set(op));
        let taken = equality | rs1.lt(rs2).mux(on_less, on_ge);
        // JALR forwards the ALU result to the target, but prediction is checked in parallel.
        let pc_match = sum_matches("pcMatch", base, offset, predicted, 1);
        let jalr_match = sum_matches("jalrMatch", rs1, offset, predicted, 1);
        let mismatch = predicted.bit(0) | !jalr.mux(jalr_match, pc_match);
        io.taken.connect(taken);
        io.target.connect(target);
        io.next_pc.connect(taken.mux(target, fall_through));
        io.mispredict.connect(taken.mux(mismatch, fall_mismatch));
    }
}
