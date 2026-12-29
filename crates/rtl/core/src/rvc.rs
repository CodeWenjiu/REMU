use crate::CoreConfig;
use nzea::{Value, mux_tree};

fn fill<'a>(bit: Value<'a>, count: u32) -> Value<'a> {
    bit.as_sint().pad(count).as_uint()
}

fn i_type<'a>(
    imm12: Value<'a>,
    rs1: Value<'a>,
    funct3: u32,
    dest: Value<'a>,
    opcode: u32,
) -> Value<'a> {
    let c = imm12.circuit();
    imm12
        .cat(rs1)
        .cat(c.uint(u64::from(funct3), 3))
        .cat(dest)
        .cat(c.uint(u64::from(opcode), 7))
}

fn s_type<'a>(
    imm12: Value<'a>,
    src2: Value<'a>,
    src1: Value<'a>,
    funct3: u32,
    opcode: u32,
) -> Value<'a> {
    let c = imm12.circuit();
    imm12
        .bits(11, 5)
        .cat(src2)
        .cat(src1)
        .cat(c.uint(u64::from(funct3), 3))
        .cat(imm12.bits(4, 0))
        .cat(c.uint(u64::from(opcode), 7))
}

fn r_type<'a>(
    funct7: u32,
    src2: Value<'a>,
    src1: Value<'a>,
    funct3: u32,
    dest: Value<'a>,
    opcode: u32,
) -> Value<'a> {
    let c = src2.circuit();
    c.uint(u64::from(funct7), 7)
        .cat(src2)
        .cat(src1)
        .cat(c.uint(u64::from(funct3), 3))
        .cat(dest)
        .cat(c.uint(u64::from(opcode), 7))
}

fn b_type<'a>(imm13: Value<'a>, src2: Value<'a>, src1: Value<'a>, funct3: u32) -> Value<'a> {
    let c = imm13.circuit();
    imm13
        .bit(12)
        .cat(imm13.bits(10, 5))
        .cat(src2)
        .cat(src1)
        .cat(c.uint(u64::from(funct3), 3))
        .cat(imm13.bits(4, 1))
        .cat(imm13.bit(11))
        .cat(c.uint(0x63, 7))
}

fn j_type<'a>(imm21: Value<'a>, dest: Value<'a>) -> Value<'a> {
    let c = imm21.circuit();
    imm21
        .bit(20)
        .cat(imm21.bits(10, 1))
        .cat(imm21.bit(11))
        .cat(imm21.bits(19, 12))
        .cat(dest)
        .cat(c.uint(0x6f, 7))
}

pub(crate) fn can_redirect(low: Value<'_>, xlen: crate::Xlen) -> Value<'_> {
    let quadrant = low.bits(1, 0);
    let f3 = low.bits(15, 13);
    let direct = if xlen == crate::Xlen::Rv32 {
        f3.bits(1, 0).eq_uint(1)
    } else {
        f3.eq_uint(5)
    };
    let jump_or_branch = quadrant.eq_uint(1) & (direct | f3.bits(2, 1).eq_uint(3));
    let indirect = quadrant.eq_uint(2)
        & f3.eq_uint(4)
        & low.bits(6, 2).eq_uint(0)
        & low.bits(11, 7).or_reduce();
    let opcode = low.bits(6, 0);
    let branch = opcode.eq_uint(0x63) & low.bits(14, 13).neq_uint(1);
    let jalr = opcode.eq_uint(0x67) & low.bits(14, 12).eq_uint(0);
    jump_or_branch | indirect | branch | jalr | opcode.eq_uint(0x6f)
}

pub(crate) fn expand<'a>(inst: Value<'a>, cfg: CoreConfig) -> Value<'a> {
    let c = inst.circuit();
    let hw = inst.bits(15, 0);
    let is64 = cfg.width() == 64;
    let has_f = cfg.isa.has_f;

    let op = hw.bits(1, 0);
    let f3 = hw.bits(15, 13);
    let rd = hw.bits(11, 7);
    let rs2 = hw.bits(6, 2);
    let rs1p = c.uint(1, 2).cat(hw.bits(9, 7));
    let rdp = c.uint(1, 2).cat(hw.bits(4, 2));
    let x0 = c.uint(0, 5);
    let x1 = c.uint(1, 5);
    let x2 = c.uint(2, 5);

    let illegal = c.uint(0, 32);

    let addi4spn_imm = c
        .uint(0, 2)
        .cat(hw.bits(10, 7))
        .cat(hw.bits(12, 11))
        .cat(hw.bit(5))
        .cat(hw.bit(6))
        .cat(c.uint(0, 2));
    let c_addi4spn = addi4spn_imm
        .eq_uint(0)
        .mux(illegal, i_type(addi4spn_imm, x2, 0, rdp, 0x13));
    let lw_imm = c
        .uint(0, 5)
        .cat(hw.bit(5))
        .cat(hw.bits(12, 10))
        .cat(hw.bit(6))
        .cat(c.uint(0, 2));
    let ld_imm = c
        .uint(0, 4)
        .cat(hw.bits(6, 5))
        .cat(hw.bits(12, 10))
        .cat(c.uint(0, 3));
    let c_lw = i_type(lw_imm, rs1p, 2, rdp, 0x03);
    let c_flw_or_ld = if is64 {
        i_type(ld_imm, rs1p, 3, rdp, 0x03)
    } else if has_f {
        i_type(lw_imm, rs1p, 2, rdp, 0x07)
    } else {
        illegal
    };
    let c_sw = s_type(lw_imm, rdp, rs1p, 2, 0x23);
    let c_fsw_or_sd = if is64 {
        s_type(ld_imm, rdp, rs1p, 3, 0x23)
    } else if has_f {
        s_type(lw_imm, rdp, rs1p, 2, 0x27)
    } else {
        illegal
    };
    let q0 = mux_tree(
        f3,
        &[
            c_addi4spn,
            illegal,
            c_lw,
            c_flw_or_ld,
            illegal,
            illegal,
            c_sw,
            c_fsw_or_sd,
        ],
    );

    let ci_imm = fill(hw.bit(12), 7).cat(hw.bits(6, 2));
    let c_addi = i_type(ci_imm, rd, 0, rd, 0x13);
    let j_off = fill(hw.bit(12), 10)
        .cat(hw.bit(8))
        .cat(hw.bits(10, 9))
        .cat(hw.bit(6))
        .cat(hw.bit(7))
        .cat(hw.bit(2))
        .cat(hw.bit(11))
        .cat(hw.bits(5, 3))
        .cat(c.uint(0, 1));
    let c_jal_or_addiw = if is64 {
        i_type(ci_imm, rd, 0, rd, 0x1b)
    } else {
        j_type(j_off, x1)
    };
    let c_li = i_type(ci_imm, x0, 0, rd, 0x13);
    let addi16sp_imm = fill(hw.bit(12), 3)
        .cat(hw.bits(4, 3))
        .cat(hw.bit(5))
        .cat(hw.bit(2))
        .cat(hw.bit(6))
        .cat(c.uint(0, 4));
    let c_addi16sp = i_type(addi16sp_imm, x2, 0, x2, 0x13);
    let c_lui = fill(hw.bit(12), 15)
        .cat(hw.bits(6, 2))
        .cat(rd)
        .cat(c.uint(0x37, 7));
    let c_addi16sp_or_lui = rd.eq_uint(2).mux(c_addi16sp, c_lui);

    let shamt_bit = if is64 { hw.bit(12) } else { c.uint(0, 1) };
    let shamt = shamt_bit.cat(hw.bits(6, 2));
    let c_srli = i_type(c.uint(0, 6).cat(shamt), rs1p, 5, rs1p, 0x13);
    let c_srai = i_type(c.uint(0x10, 6).cat(shamt), rs1p, 5, rs1p, 0x13);
    let c_andi = i_type(ci_imm, rs1p, 7, rs1p, 0x13);
    let alu_sub_op = hw.bits(6, 5);
    let alu0 = mux_tree(
        alu_sub_op,
        &[
            r_type(0x20, rdp, rs1p, 0, rs1p, 0x33),
            r_type(0x00, rdp, rs1p, 4, rs1p, 0x33),
            r_type(0x00, rdp, rs1p, 6, rs1p, 0x33),
            r_type(0x00, rdp, rs1p, 7, rs1p, 0x33),
        ],
    );
    let alu1 = if is64 {
        mux_tree(
            alu_sub_op,
            &[
                r_type(0x20, rdp, rs1p, 0, rs1p, 0x3b),
                r_type(0x00, rdp, rs1p, 0, rs1p, 0x3b),
                illegal,
                illegal,
            ],
        )
    } else {
        illegal
    };
    let c_alu_reg = hw.bit(12).mux(alu1, alu0);
    let c_misc_alu = mux_tree(hw.bits(11, 10), &[c_srli, c_srai, c_andi, c_alu_reg]);

    let c_j = j_type(j_off, x0);
    let b_off = fill(hw.bit(12), 5)
        .cat(hw.bits(6, 5))
        .cat(hw.bit(2))
        .cat(hw.bits(11, 10))
        .cat(hw.bits(4, 3))
        .cat(c.uint(0, 1));
    let c_beqz = b_type(b_off, x0, rs1p, 0);
    let c_bnez = b_type(b_off, x0, rs1p, 1);

    let q1 = mux_tree(
        f3,
        &[
            c_addi,
            c_jal_or_addiw,
            c_li,
            c_addi16sp_or_lui,
            c_misc_alu,
            c_j,
            c_beqz,
            c_bnez,
        ],
    );

    let c_slli = i_type(c.uint(0, 6).cat(shamt), rd, 1, rd, 0x13);
    let lwsp_imm = c
        .uint(0, 4)
        .cat(hw.bits(3, 2))
        .cat(hw.bit(12))
        .cat(hw.bits(6, 4))
        .cat(c.uint(0, 2));
    let ldsp_imm = c
        .uint(0, 3)
        .cat(hw.bits(4, 2))
        .cat(hw.bit(12))
        .cat(hw.bits(6, 5))
        .cat(c.uint(0, 3));
    let c_lwsp = i_type(lwsp_imm, x2, 2, rd, 0x03);
    let c_flwsp_or_ldsp = if is64 {
        i_type(ldsp_imm, x2, 3, rd, 0x03)
    } else if has_f {
        i_type(lwsp_imm, x2, 2, rd, 0x07)
    } else {
        illegal
    };

    let rs2_zero = rs2.eq_uint(0);
    let rd_zero = rd.eq_uint(0);
    let c_jr = rd_zero.mux(illegal, i_type(c.uint(0, 12), rd, 0, x0, 0x67));
    let c_mv = r_type(0x00, rs2, x0, 0, rd, 0x33);
    let c_ebreak = c.uint(0x0010_0073, 32);
    let c_jalr = i_type(c.uint(0, 12), rd, 0, x1, 0x67);
    let c_add = r_type(0x00, rs2, rd, 0, rd, 0x33);
    let c_cr_zero = rd_zero.mux(c_ebreak, c_jalr);
    let c_cr_high = rs2_zero.mux(c_cr_zero, c_add);
    let c_cr_low = rs2_zero.mux(c_jr, c_mv);
    let c_cr = hw.bit(12).mux(c_cr_high, c_cr_low);

    let swsp_imm = c
        .uint(0, 4)
        .cat(hw.bits(8, 7))
        .cat(hw.bits(12, 9))
        .cat(c.uint(0, 2));
    let sdsp_imm = c
        .uint(0, 3)
        .cat(hw.bits(9, 7))
        .cat(hw.bits(12, 10))
        .cat(c.uint(0, 3));
    let c_swsp = s_type(swsp_imm, rs2, x2, 2, 0x23);
    let c_fswsp_or_sdsp = if is64 {
        s_type(sdsp_imm, rs2, x2, 3, 0x23)
    } else if has_f {
        s_type(swsp_imm, rs2, x2, 2, 0x27)
    } else {
        illegal
    };
    let q2 = mux_tree(
        f3,
        &[
            c_slli,
            illegal,
            c_lwsp,
            c_flwsp_or_ldsp,
            c_cr,
            illegal,
            c_swsp,
            c_fswsp_or_sdsp,
        ],
    );

    mux_tree(op, &[q0, q1, q2, illegal])
}

#[cfg(test)]
mod tests {
    use super::expand;
    use crate::{CoreConfig, Xlen};
    use nzea::{Circuit, Type::UInt};
    use std::fmt::Write as _;

    fn concat(parts: &[(u32, u32)]) -> u32 {
        parts.iter().fold(0u64, |acc, &(value, width)| {
            let mask = if width == 32 {
                u64::from(u32::MAX)
            } else {
                (1u64 << width) - 1
            };
            (acc << width) | (u64::from(value) & mask)
        }) as u32
    }

    fn reference(inst: u16, width: u32, has_f: bool) -> u32 {
        let hw = u32::from(inst);
        let is64 = width == 64;
        let field = |hi: u32, lo: u32| (hw >> lo) & ((1u32 << (hi - lo + 1)) - 1);
        let bit = |index: u32| (hw >> index) & 1;
        let fill = |count: u32, value: u32| {
            if value != 0 { (1u32 << count) - 1 } else { 0 }
        };
        let i_type = |imm12: u32, rs1: u32, funct3: u32, dest: u32, opcode: u32| {
            concat(&[(imm12, 12), (rs1, 5), (funct3, 3), (dest, 5), (opcode, 7)])
        };
        let s_type = |imm12: u32, src2: u32, src1: u32, funct3: u32, opcode: u32| {
            concat(&[
                ((imm12 >> 5) & 0x7f, 7),
                (src2, 5),
                (src1, 5),
                (funct3, 3),
                (imm12 & 0x1f, 5),
                (opcode, 7),
            ])
        };
        let r_type = |funct7: u32, src2: u32, src1: u32, funct3: u32, dest: u32, opcode: u32| {
            concat(&[
                (funct7, 7),
                (src2, 5),
                (src1, 5),
                (funct3, 3),
                (dest, 5),
                (opcode, 7),
            ])
        };
        let b_type = |imm13: u32, src2: u32, src1: u32, funct3: u32| {
            concat(&[
                ((imm13 >> 12) & 1, 1),
                ((imm13 >> 5) & 0x3f, 6),
                (src2, 5),
                (src1, 5),
                (funct3, 3),
                ((imm13 >> 1) & 0xf, 4),
                ((imm13 >> 11) & 1, 1),
                (0x63, 7),
            ])
        };
        let j_type = |imm21: u32, dest: u32| {
            concat(&[
                ((imm21 >> 20) & 1, 1),
                ((imm21 >> 1) & 0x3ff, 10),
                ((imm21 >> 11) & 1, 1),
                ((imm21 >> 12) & 0xff, 8),
                (dest, 5),
                (0x6f, 7),
            ])
        };

        let op = field(1, 0);
        let f3 = field(15, 13);
        let rd = field(11, 7);
        let rs2 = field(6, 2);
        let rs1p = concat(&[(1, 2), (field(9, 7), 3)]);
        let rdp = concat(&[(1, 2), (field(4, 2), 3)]);
        let x0 = 0;
        let x1 = 1;
        let x2 = 2;
        let illegal = 0;

        let addi4spn_imm = concat(&[
            (0, 2),
            (field(10, 7), 4),
            (field(12, 11), 2),
            (bit(5), 1),
            (bit(6), 1),
            (0, 2),
        ]);
        let c_addi4spn = if addi4spn_imm == 0 {
            illegal
        } else {
            i_type(addi4spn_imm, x2, 0, rdp, 0x13)
        };
        let lw_imm = concat(&[(0, 5), (bit(5), 1), (field(12, 10), 3), (bit(6), 1), (0, 2)]);
        let ld_imm = concat(&[(0, 4), (field(6, 5), 2), (field(12, 10), 3), (0, 3)]);
        let c_lw = i_type(lw_imm, rs1p, 2, rdp, 0x03);
        let c_flw_or_ld = if is64 {
            i_type(ld_imm, rs1p, 3, rdp, 0x03)
        } else if has_f {
            i_type(lw_imm, rs1p, 2, rdp, 0x07)
        } else {
            illegal
        };
        let c_sw = s_type(lw_imm, rdp, rs1p, 2, 0x23);
        let c_fsw_or_sd = if is64 {
            s_type(ld_imm, rdp, rs1p, 3, 0x23)
        } else if has_f {
            s_type(lw_imm, rdp, rs1p, 2, 0x27)
        } else {
            illegal
        };
        let q0 = [
            c_addi4spn,
            illegal,
            c_lw,
            c_flw_or_ld,
            illegal,
            illegal,
            c_sw,
            c_fsw_or_sd,
        ][f3 as usize];

        let ci_imm = concat(&[(fill(7, bit(12)), 7), (field(6, 2), 5)]);
        let c_addi = i_type(ci_imm, rd, 0, rd, 0x13);
        let j_off = concat(&[
            (fill(10, bit(12)), 10),
            (bit(8), 1),
            (field(10, 9), 2),
            (bit(6), 1),
            (bit(7), 1),
            (bit(2), 1),
            (bit(11), 1),
            (field(5, 3), 3),
            (0, 1),
        ]);
        let c_jal_or_addiw = if is64 {
            i_type(ci_imm, rd, 0, rd, 0x1b)
        } else {
            j_type(j_off, x1)
        };
        let c_li = i_type(ci_imm, x0, 0, rd, 0x13);
        let addi16sp_imm = concat(&[
            (fill(3, bit(12)), 3),
            (field(4, 3), 2),
            (bit(5), 1),
            (bit(2), 1),
            (bit(6), 1),
            (0, 4),
        ]);
        let c_addi16sp = i_type(addi16sp_imm, x2, 0, x2, 0x13);
        let c_lui = concat(&[
            (fill(15, bit(12)), 15),
            (field(6, 2), 5),
            (rd, 5),
            (0x37, 7),
        ]);
        let c_addi16sp_or_lui = if rd == 2 { c_addi16sp } else { c_lui };

        let shamt = concat(&[(if is64 { bit(12) } else { 0 }, 1), (field(6, 2), 5)]);
        let c_srli = i_type(concat(&[(0, 6), (shamt, 6)]), rs1p, 5, rs1p, 0x13);
        let c_srai = i_type(concat(&[(0x10, 6), (shamt, 6)]), rs1p, 5, rs1p, 0x13);
        let c_andi = i_type(ci_imm, rs1p, 7, rs1p, 0x13);
        let alu_sub_op = field(6, 5) as usize;
        let alu0 = [
            r_type(0x20, rdp, rs1p, 0, rs1p, 0x33),
            r_type(0x00, rdp, rs1p, 4, rs1p, 0x33),
            r_type(0x00, rdp, rs1p, 6, rs1p, 0x33),
            r_type(0x00, rdp, rs1p, 7, rs1p, 0x33),
        ][alu_sub_op];
        let alu1 = if is64 {
            [
                r_type(0x20, rdp, rs1p, 0, rs1p, 0x3b),
                r_type(0x00, rdp, rs1p, 0, rs1p, 0x3b),
                illegal,
                illegal,
            ][alu_sub_op]
        } else {
            illegal
        };
        let c_alu_reg = if bit(12) != 0 { alu1 } else { alu0 };
        let c_misc_alu = [c_srli, c_srai, c_andi, c_alu_reg][field(11, 10) as usize];

        let c_j = j_type(j_off, x0);
        let b_off = concat(&[
            (fill(5, bit(12)), 5),
            (field(6, 5), 2),
            (bit(2), 1),
            (field(11, 10), 2),
            (field(4, 3), 2),
            (0, 1),
        ]);
        let c_beqz = b_type(b_off, x0, rs1p, 0);
        let c_bnez = b_type(b_off, x0, rs1p, 1);
        let q1 = [
            c_addi,
            c_jal_or_addiw,
            c_li,
            c_addi16sp_or_lui,
            c_misc_alu,
            c_j,
            c_beqz,
            c_bnez,
        ][f3 as usize];

        let c_slli = i_type(concat(&[(0, 6), (shamt, 6)]), rd, 1, rd, 0x13);
        let lwsp_imm = concat(&[
            (0, 4),
            (field(3, 2), 2),
            (bit(12), 1),
            (field(6, 4), 3),
            (0, 2),
        ]);
        let ldsp_imm = concat(&[
            (0, 3),
            (field(4, 2), 3),
            (bit(12), 1),
            (field(6, 5), 2),
            (0, 3),
        ]);
        let c_lwsp = i_type(lwsp_imm, x2, 2, rd, 0x03);
        let c_flwsp_or_ldsp = if is64 {
            i_type(ldsp_imm, x2, 3, rd, 0x03)
        } else if has_f {
            i_type(lwsp_imm, x2, 2, rd, 0x07)
        } else {
            illegal
        };

        let rs2_zero = rs2 == 0;
        let rd_zero = rd == 0;
        let c_jr = if rd_zero {
            illegal
        } else {
            i_type(0, rd, 0, x0, 0x67)
        };
        let c_mv = r_type(0x00, rs2, x0, 0, rd, 0x33);
        let c_ebreak = 0x0010_0073;
        let c_jalr = i_type(0, rd, 0, x1, 0x67);
        let c_add = r_type(0x00, rs2, rd, 0, rd, 0x33);
        let c_cr_zero = if rd_zero { c_ebreak } else { c_jalr };
        let c_cr_high = if rs2_zero { c_cr_zero } else { c_add };
        let c_cr_low = if rs2_zero { c_jr } else { c_mv };
        let c_cr = if bit(12) != 0 { c_cr_high } else { c_cr_low };

        let swsp_imm = concat(&[(0, 4), (field(8, 7), 2), (field(12, 9), 4), (0, 2)]);
        let sdsp_imm = concat(&[(0, 3), (field(9, 7), 3), (field(12, 10), 3), (0, 3)]);
        let c_swsp = s_type(swsp_imm, rs2, x2, 2, 0x23);
        let c_fswsp_or_sdsp = if is64 {
            s_type(sdsp_imm, rs2, x2, 3, 0x23)
        } else if has_f {
            s_type(swsp_imm, rs2, x2, 2, 0x27)
        } else {
            illegal
        };
        let q2 = [
            c_slli,
            illegal,
            c_lwsp,
            c_flwsp_or_ldsp,
            c_cr,
            illegal,
            c_swsp,
            c_fswsp_or_sdsp,
        ][f3 as usize];

        [q0, q1, q2, illegal][op as usize]
    }

    nzea::interface! {
        struct RvcExpandIo() {
            inst: Input(UInt(16)),
            out: Output(UInt(32)),
            control: Output(UInt(1)),
        }
    }

    fn design(cfg: CoreConfig) -> Circuit {
        let c = Circuit::with_ports("RvcExpand", &RvcExpandIo::ports());
        let io = RvcExpandIo::bind(&c);
        io.out.connect(expand(io.inst, cfg));
        io.control
            .connect(super::can_redirect(io.inst, cfg.isa.xlen));
        c
    }

    const TB: &str = r#"
module tb;
  reg [15:0] inst;
  wire [31:0] out;
  wire control;
  wire [15:0] low = inst[1:0] == 3 ? inst : out[15:0];
  wire branch = low[6:0] == 7'h63 && low[14:13] != 1;
  wire jump = low[6:0] == 7'h6f || (low[6:0] == 7'h67 && low[14:12] == 0);
  reg [31:0] expected [0:65535];
  RvcExpand dut(.*);
  integer i;
  initial begin
    $readmemh("expected.hex", expected);
    for (i = 0; i < 65536; i = i + 1) begin
      inst = i;
      #1;
      if (control !== (branch || jump))
        $fatal(1, "wrong control classification inst=%h expanded=%h", inst, out);
      if (out !== expected[i]) begin
        $display("inst=%h out=%h expected=%h", inst, out, expected[i]);
        $fatal(1);
      end
    end
    $display("BEHAVIOR_PASS rvc");
    $finish;
  end
endmodule
"#;

    #[test]
    fn expands_all_halfwords_for_each_config() {
        for (xlen, has_f) in [
            (Xlen::Rv32, false),
            (Xlen::Rv32, true),
            (Xlen::Rv64, false),
            (Xlen::Rv64, true),
        ] {
            let cfg = CoreConfig {
                isa: crate::Isa {
                    has_f,
                    has_c: true,
                    ..crate::Isa::i(xlen)
                },
                reset_pc: 0,
                policy: crate::CorePolicy::BASELINE,
            };
            let design = design(cfg);
            let dir = nzea_test::lower(&design, "RvcExpand");
            let mut expected = String::with_capacity(65536 * 9);
            for inst in 0..=u16::MAX {
                writeln!(
                    expected,
                    "{:08x}",
                    reference(inst, cfg.width(), cfg.isa.has_f)
                )
                .unwrap();
            }
            std::fs::write(dir.path().join("expected.hex"), expected).unwrap();
            std::fs::write(dir.path().join("tb.sv"), TB).unwrap();
            nzea_test::run(
                "iverilog",
                &["-g2012", "-s", "tb", "-o", "sim.vvp", "design.sv", "tb.sv"],
                dir.path(),
            );
            let out = nzea_test::run("vvp", &["sim.vvp"], dir.path());
            assert!(out.contains("BEHAVIOR_PASS"), "missing pass marker:\n{out}");
        }
    }
}
