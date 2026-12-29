use crate::{
    CoreConfig, Xlen,
    back::int::{Alu, BruOp, SysuOp},
    fp,
    signals::Decoded,
};
use nzea::{BitPat, Circuit, Generator, Type::UInt, Value, decode, mux_1h, mux_lookup};

nzea::interface! {
    pub struct IduIo(cfg: CoreConfig) {
        inst: Input(UInt(32)),
        out: Output(Decoded(cfg)),
    }
}

pub struct Idu(pub CoreConfig);

#[derive(Clone, Copy)]
enum Srcs {
    NoOperand,
    Rs1Rs2,
    Rs1Imm,
    ImmZero,
    PcImm,
    Rs1ImmRs2,
    PcRs1Rs2,
    Rs1Csr,
    ImmCsr,
}

enum Imm {
    I,
    S,
    B,
    U,
    J,
    Z,
}

#[derive(Clone, Copy)]
enum AluOp {
    Add,
    Sub,
    And,
    Or,
    Xor,
    Sll,
    Srl,
    Sra,
    Slt,
    Sltu,
    Addw,
    Subw,
    Sllw,
    Srlw,
    Sraw,
}

enum LsuOp {
    Lb,
    Lh,
    Lw,
    Lbu,
    Lhu,
    Sb,
    Sh,
    Sw,
    Ld,
    Sd,
    Lwu,
}

const IMM_LO: u32 = Srcs::ImmCsr as u32 + 1;
const WRITE: u32 = IMM_LO + Imm::Z as u32 + 1;
const BACKEND: u32 = WRITE + 1;
const OP_LO: u32 = BACKEND + 1;

fn control(srcs: Srcs, imm: Imm, mem: bool, op: u64) -> u64 {
    let writes = !matches!(srcs, Srcs::NoOperand | Srcs::Rs1ImmRs2 | Srcs::PcRs1Rs2);
    (op << OP_LO)
        | (u64::from(mem) << BACKEND)
        | (u64::from(writes) << WRITE)
        | (1 << (IMM_LO + imm as u32))
        | (1 << srcs as u32)
}

fn opcode(code: u8) -> BitPat {
    BitPat::new(&format!("b???????_?????_?????_???_?????_{code:07b}"))
}

fn i(code: u8, f3: u8) -> BitPat {
    BitPat::new(&format!("b???????_?????_?????_{f3:03b}_?????_{code:07b}"))
}

fn r(code: u8, f3: u8, f7: u8) -> BitPat {
    BitPat::new(&format!("b{f7:07b}_?????_?????_{f3:03b}_?????_{code:07b}"))
}

fn blank(n: usize) -> String {
    "?".repeat(n)
}

fn fp_fma(opcode: &str) -> BitPat {
    BitPat::new(&format!("b{}00{}{opcode}", blank(5), blank(18)))
}

fn fp_reg(f7: &str, rs2: &str, rm: &str) -> BitPat {
    BitPat::new(&format!("b{f7}{rs2}{}{rm}{}1010011", blank(5), blank(5)))
}

struct FpRow {
    pattern: BitPat,
    op: u32,
    srcs: Srcs,
    imm: Imm,
    mem: bool,
    lsu: Option<LsuOp>,
    gpr: bool,
}

fn fp_rows() -> Vec<FpRow> {
    use Imm::*;
    use LsuOp::*;
    use Srcs::*;

    let compute = |pattern, op, gpr| FpRow {
        pattern,
        op,
        srcs: NoOperand,
        imm: I,
        mem: false,
        lsu: None,
        gpr,
    };
    let arith = |f7, rs2, rm, op, gpr| compute(fp_reg(f7, rs2, rm), op, gpr);
    vec![
        compute(fp_fma("1000011"), 0, false),
        compute(fp_fma("1000111"), 1, false),
        compute(fp_fma("1001011"), 2, false),
        compute(fp_fma("1001111"), 3, false),
        arith("0000000", "?????", "???", 4, false),
        arith("0000100", "?????", "???", 5, false),
        arith("0001000", "?????", "???", 6, false),
        arith("0001100", "?????", "???", 7, false),
        arith("0101100", "00000", "???", 8, false),
        arith("1010000", "?????", "010", 9, true),
        arith("1010000", "?????", "001", 10, true),
        arith("1010000", "?????", "000", 11, true),
        arith("1100000", "00000", "???", 12, true),
        arith("1100000", "00001", "???", 13, true),
        arith("1101000", "00000", "???", 14, false),
        arith("1101000", "00001", "???", 15, false),
        arith("0010000", "?????", "000", 16, false),
        arith("0010000", "?????", "001", 17, false),
        arith("0010000", "?????", "010", 18, false),
        arith("0010100", "?????", "000", 19, false),
        arith("0010100", "?????", "001", 20, false),
        arith("1110000", "00000", "000", 21, true),
        arith("1110000", "00000", "001", 22, true),
        arith("1111000", "00000", "000", 23, false),
        FpRow {
            pattern: i(0x07, 2),
            op: fp::OP_FLW,
            srcs: Rs1Imm,
            imm: I,
            mem: true,
            lsu: Some(Lw),
            gpr: false,
        },
        FpRow {
            pattern: i(0x27, 2),
            op: fp::OP_FSW,
            srcs: Rs1ImmRs2,
            imm: S,
            mem: true,
            lsu: Some(Sw),
            gpr: false,
        },
    ]
}

fn rows(cfg: CoreConfig) -> Vec<(BitPat, u64)> {
    use AluOp::*;
    use BruOp::*;
    use Imm::*;
    use LsuOp::*;
    use Srcs::*;
    use SysuOp::*;

    let rv64 = cfg.isa.xlen == Xlen::Rv64;
    let payload = Alu(cfg.isa.xlen).op_width();
    let int = |tag: u64, op: u64| (tag << payload) | op;
    let alu = |op: AluOp| int(0, 1 << op as u32);
    let bru = |op: BruOp| int(1, op.lit());
    let sys = |op: SysuOp| int(if cfg.isa.has_m { 4 } else { 2 }, op as u64);
    let mut rows = Vec::new();
    let mut add = |pat, srcs, imm, op| rows.push((pat, control(srcs, imm, false, op)));

    add(opcode(0x37), ImmZero, U, alu(Add));
    add(opcode(0x17), PcImm, U, alu(Add));
    add(opcode(0x6f), PcImm, J, bru(Jal));
    add(i(0x67, 0), Rs1Imm, I, bru(Jalr));
    for (f3, op) in [(0, Beq), (1, Bne), (4, Blt), (5, Bge), (6, Bltu), (7, Bgeu)] {
        add(i(0x63, f3), PcRs1Rs2, B, bru(op));
    }

    for (f3, op) in [(0, Add), (2, Slt), (3, Sltu), (4, Xor), (6, Or), (7, And)] {
        add(i(0x13, f3), Rs1Imm, I, alu(op));
        add(r(0x33, f3, 0), Rs1Rs2, I, alu(op));
    }
    add(r(0x33, 0, 0x20), Rs1Rs2, I, alu(Sub));
    for (f3, f7, op, word) in [(1, 0, Sll, Sllw), (5, 0, Srl, Srlw), (5, 0x20, Sra, Sraw)] {
        let shift = if rv64 {
            let f6 = f7 >> 1;
            BitPat::new(&format!("b{f6:06b}_??????_?????_{f3:03b}_?????_0010011"))
        } else {
            r(0x13, f3, f7)
        };
        add(shift, Rs1Imm, I, alu(op));
        add(r(0x33, f3, f7), Rs1Rs2, I, alu(op));
        if rv64 {
            add(r(0x1b, f3, f7), Rs1Imm, I, alu(word));
            add(r(0x3b, f3, f7), Rs1Rs2, I, alu(word));
        }
    }
    if rv64 {
        add(i(0x1b, 0), Rs1Imm, I, alu(Addw));
        add(r(0x3b, 0, 0), Rs1Rs2, I, alu(Addw));
        add(r(0x3b, 0, 0x20), Rs1Rs2, I, alu(Subw));
    }

    add(i(0x0f, 0), NoOperand, I, sys(Fence));
    for (word, op) in [
        (0x00000073, Ecall),
        (0x00100073, Ebreak),
        (0x30200073, Mret),
    ] {
        add(BitPat::new(&format!("b{word:032b}")), NoOperand, I, sys(op));
    }
    for (f3, reg, imm) in [(1, Csrrw, Csrrwi), (2, Csrrs, Csrrsi), (3, Csrrc, Csrrci)] {
        add(i(0x73, f3), Rs1Csr, I, sys(reg));
        add(i(0x73, f3 + 4), ImmCsr, Z, sys(imm));
    }

    if cfg.isa.has_m {
        for bit in 0..4 {
            add(r(0x33, bit, 1), Rs1Rs2, I, int(2, 1 << bit));
            add(r(0x33, bit + 4, 1), Rs1Rs2, I, int(3, 1 << bit));
            if rv64 {
                add(r(0x3b, bit + 4, 1), Rs1Rs2, I, int(3, 1 << (bit + 4)));
            }
        }
        if rv64 {
            add(r(0x3b, 0, 1), Rs1Rs2, I, int(2, 1 << 4));
        }
    }

    if cfg.isa.has_f {
        for row in fp_rows() {
            let op = match row.lsu {
                Some(lsu) => 1 << lsu as u32,
                None => alu(Add),
            };
            let base = control(row.srcs, row.imm, row.mem, op);
            let word = if row.gpr {
                base | (1 << WRITE)
            } else {
                base & !(1 << WRITE)
            };
            rows.push((row.pattern, word));
        }
    }

    let mut mem = |pat, srcs, imm, op: LsuOp| {
        rows.push((pat, control(srcs, imm, true, 1 << op as u32)));
    };
    for (f3, op) in [(0, Lb), (1, Lh), (2, Lw), (4, Lbu), (5, Lhu)] {
        mem(i(0x03, f3), Rs1Imm, I, op);
    }
    for (f3, op) in [(0, Sb), (1, Sh), (2, Sw)] {
        mem(i(0x23, f3), Rs1ImmRs2, S, op);
    }
    if rv64 {
        mem(i(0x03, 3), Rs1Imm, I, Ld);
        mem(i(0x03, 6), Rs1Imm, I, Lwu);
        mem(i(0x23, 3), Rs1ImmRs2, S, Sd);
    }
    rows
}

fn immediate<'a>(inst: Value<'a>, shape: Value<'a>, width: u32) -> Value<'a> {
    let c = inst.circuit();
    let zero = c.uint(0, 1);
    let i = inst.bits(31, 20);
    let s = inst.bits(31, 25).cat(inst.bits(11, 7));
    let b = inst
        .bit(31)
        .cat(inst.bit(7))
        .cat(inst.bits(30, 25))
        .cat(inst.bits(11, 8))
        .cat(zero);
    let u = inst.bits(31, 12).cat(c.uint(0, 12));
    let j = inst
        .bit(31)
        .cat(inst.bits(19, 12))
        .cat(inst.bit(20))
        .cat(inst.bits(30, 21))
        .cat(zero);
    let z = zero.cat(inst.bits(19, 15));
    let values = [i, s, b, u, j, z].map(|v| v.as_sint().pad(width).as_uint());
    mux_1h(shape, &values)
}

impl Generator for Idu {
    const NAME: &'static str = "Idu";
    type Io<'a> = IduIo<'a>;

    fn parameters(&self) -> CoreConfig {
        self.0
    }

    fn validate_parameters(&self) {
        self.0.validate().expect("invalid core configuration");
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let cfg = self.0;
        let inst = io.inst;
        let out = io.out;
        let width = OP_LO + cfg.op_width();
        let default = control(Srcs::NoOperand, Imm::I, false, 0);
        let ctrl = decode(inst, width, default, &rows(cfg)).node("control");
        let shape = ctrl.bits(WRITE - 1, IMM_LO);
        let rd = ctrl.bit(WRITE).mux(inst.bits(11, 7), c.uint(0, 5));
        let codes = [
            (0x300, 1),
            (0x305, 2),
            (0x341, 3),
            (0x342, 4),
            (0x340, 5),
            (0x304, 6),
            (0x344, 7),
        ]
        .map(|(addr, code)| (c.uint(addr, 12), c.uint(code, 3)));
        for field in [out.pc, out.next_pc, out.pht_count] {
            field.connect(field.zero());
        }
        if let Some(is_rvc) = out.is_rvc {
            is_rvc.connect(c.uint(0, 1));
        }
        out.imm.connect(immediate(inst, shape, cfg.width()));
        out.rd_index.connect(rd);
        out.rs1_index.connect(inst.bits(19, 15));
        out.rs2_index.connect(inst.bits(24, 20));
        out.srcs.connect(ctrl.bits(IMM_LO - 1, 0));
        out.backend.connect(ctrl.bit(BACKEND));
        out.op.connect(ctrl.bits(width - 1, OP_LO));
        out.csr_code
            .connect(mux_lookup(inst.bits(31, 20), c.uint(0, 3), &codes));
        if let (Some(op), Some(bits)) = (out.fp_op, out.fp_inst) {
            let rows: Vec<_> = fp_rows()
                .into_iter()
                .map(|row| (row.pattern, u64::from(row.op)))
                .collect();
            let fp_op = decode(inst, fp::OP_WIDTH, u64::from(fp::OP_NONE), &rows).node("fpOp");
            op.connect(fp_op);
            bits.connect(inst);
        }
    }
}
