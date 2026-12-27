use nzea::{
    Circuit, Generator, Port,
    Type::{Bool, Clock, UInt},
    Value, interface, mux_case,
};

use super::alu::{AluGen, AluIo};
use super::reg_file::{RegFileGen, RegFileIo};
use super::shifter::{ShifterGen, ShifterIo};

interface! {
    pub(crate) struct SimpleCpuIo(width: u32) {
        clk: Input(Clock),
        rst: Input(Bool),
        pc as "PC": Output(UInt(width)),
        instruction as "Instruction": Input(UInt(width)),
        address as "Address": Output(UInt(width)),
        mem_write as "MemWrite": Output(Bool),
        write_data as "Write_data": Output(UInt(width)),
        write_strb as "Write_strb": Output(UInt(4)),
        read_data as "Read_data": Input(UInt(width)),
        mem_read as "MemRead": Output(Bool),
    }
}

pub(crate) struct SimpleCpuGen {
    width: u32,
}

impl SimpleCpuGen {
    pub(crate) fn new(data_width: i32) -> Result<Self, String> {
        if data_width != 32 {
            return Err(format!(
                "the course's simple_cpu is RV32I, got dataWidth {data_width}"
            ));
        }
        Ok(Self {
            width: data_width as u32,
        })
    }
}

fn sign_extend<'a>(bits: Value<'a>, width: u32) -> Value<'a> {
    bits.as_sint().pad(width).as_uint()
}

impl Generator for SimpleCpuGen {
    const NAME: &'static str = "simple_cpu";

    fn ports(&self) -> Vec<Port<'static>> {
        SimpleCpuIo::ports(self.width)
    }

    fn architecture(&self, c: &Circuit) {
        let width = self.width;
        let io = SimpleCpuIo::bind(c);
        let inst = io.instruction;
        let opcode = inst.bits(6, 0);
        let rd = inst.bits(11, 7);
        let funct3 = inst.bits(14, 12);
        let rs1 = inst.bits(19, 15);
        let rs2 = inst.bits(24, 20);
        let funct7 = inst.bits(31, 25);
        let bit31 = inst.bit(31);
        let bit7 = inst.bit(7);
        let bit20 = inst.bit(20);

        let imm_i = sign_extend(inst.bits(31, 20), width);
        let imm_s = sign_extend(inst.bits(31, 25).cat(inst.bits(11, 7)), width);
        let imm_b = sign_extend(
            bit31
                .cat(bit7)
                .cat(inst.bits(30, 25))
                .cat(inst.bits(11, 8))
                .cat(c.uint(0, 1)),
            width,
        );
        let imm_u = inst.bits(31, 12).cat(c.uint(0, 12));
        let imm_j = sign_extend(
            bit31
                .cat(inst.bits(19, 12))
                .cat(bit20)
                .cat(inst.bits(30, 21))
                .cat(c.uint(0, 1)),
            width,
        );

        let is_r = opcode.eq(c.uint(0x33, 7));
        let is_i = opcode.eq(c.uint(0x13, 7));
        let is_load = opcode.eq(c.uint(0x03, 7));
        let is_store = opcode.eq(c.uint(0x23, 7));
        let is_branch = opcode.eq(c.uint(0x63, 7));
        let is_jal = opcode.eq(c.uint(0x6f, 7));
        let is_jalr = opcode.eq(c.uint(0x67, 7));
        let is_lui = opcode.eq(c.uint(0x37, 7));
        let is_auipc = opcode.eq(c.uint(0x17, 7));

        let r_alu_op = mux_case(
            c.uint(0, 3),
            &[
                (
                    funct3.eq(c.uint(0, 3)) & funct7.eq(c.uint(0x20, 7)),
                    c.uint(6, 3),
                ),
                (funct3.eq(c.uint(0, 3)), c.uint(2, 3)),
                (funct3.eq(c.uint(7, 3)), c.uint(0, 3)),
                (funct3.eq(c.uint(6, 3)), c.uint(1, 3)),
                (funct3.eq(c.uint(4, 3)), c.uint(4, 3)),
                (funct3.eq(c.uint(2, 3)), c.uint(7, 3)),
                (funct3.eq(c.uint(3, 3)), c.uint(3, 3)),
            ],
        );
        let i_alu_op = mux_case(
            c.uint(2, 3),
            &[
                (funct3.eq(c.uint(7, 3)), c.uint(0, 3)),
                (funct3.eq(c.uint(6, 3)), c.uint(1, 3)),
                (funct3.eq(c.uint(4, 3)), c.uint(4, 3)),
                (funct3.eq(c.uint(2, 3)), c.uint(7, 3)),
                (funct3.eq(c.uint(3, 3)), c.uint(3, 3)),
            ],
        );
        let branch_alu_op = mux_case(
            c.uint(6, 3),
            &[
                (funct3.eq(c.uint(4, 3)), c.uint(7, 3)),
                (funct3.eq(c.uint(5, 3)), c.uint(7, 3)),
                (funct3.eq(c.uint(6, 3)), c.uint(3, 3)),
                (funct3.eq(c.uint(7, 3)), c.uint(3, 3)),
            ],
        );
        let alu_op = mux_case(
            c.uint(0, 3),
            &[
                (is_r, r_alu_op),
                (is_i, i_alu_op),
                (
                    is_load | is_store | is_jal | is_jalr | is_auipc,
                    c.uint(2, 3),
                ),
                (is_branch, branch_alu_op),
            ],
        );

        let reg_write = is_r | is_i | is_load | is_jal | is_jalr | is_lui | is_auipc;
        let alu_a_sel = is_jal | is_auipc;
        let alu_b_sel = is_i | is_load | is_store | is_jal | is_jalr | is_auipc | is_lui;
        let wb_sel = mux_case(
            c.uint(0, 2),
            &[
                (is_load, c.uint(1, 2)),
                (is_jal | is_jalr, c.uint(2, 2)),
                (is_lui, c.uint(3, 2)),
            ],
        );
        let shift_sel = (is_r | is_i) & (funct3.eq(c.uint(1, 3)) | funct3.eq(c.uint(5, 3)));
        let shift_op = mux_case(
            c.uint(0, 2),
            &[
                (
                    (is_r | is_i) & funct3.eq(c.uint(5, 3)) & funct7.eq(c.uint(0x20, 7)),
                    c.uint(3, 2),
                ),
                ((is_r | is_i) & funct3.eq(c.uint(5, 3)), c.uint(2, 2)),
            ],
        );
        let imm_for_alu = mux_case(
            imm_i,
            &[
                (is_store, imm_s),
                (is_branch, imm_b),
                (is_jal, imm_j),
                (is_lui | is_auipc, imm_u),
            ],
        );

        let rf_def = c.ext_module(
            RegFileGen::NAME,
            RegFileGen::NAME,
            &RegFileIo::ports(width, 5),
            &[],
        );
        let rf_instance = c.instance("rf", &rf_def);
        let rf = RegFileIo::instance(&rf_instance);
        rf.clk.connect(io.clk);
        rf.raddr1.connect(rs1);
        rf.raddr2.connect(rs2);

        let alu_def = c.ext_module(AluGen::NAME, AluGen::NAME, &AluIo::ports(width), &[]);
        let alu_instance = c.instance("alu", &alu_def);
        let alu = AluIo::instance(&alu_instance);
        let alu_a = alu_a_sel.mux(io.pc, rf.rdata1);
        let alu_b = alu_b_sel.mux(imm_for_alu, rf.rdata2);
        alu.a.connect(alu_a);
        alu.b.connect(alu_b);
        alu.alu_op.connect(alu_op);
        let alu_result = alu.result;
        let alu_zero = alu.zero;
        let alu_less = alu_result.bit(0);

        let shifter_def = c.ext_module(
            ShifterGen::NAME,
            ShifterGen::NAME,
            &ShifterIo::ports(width),
            &[],
        );
        let shifter_instance = c.instance("shifter", &shifter_def);
        let shifter = ShifterIo::instance(&shifter_instance);
        let shift_amount = mux_case(rf.rdata2.bits(4, 0), &[(is_i, imm_i.bits(4, 0))]);
        shifter.a.connect(rf.rdata1);
        shifter.b.connect(shift_amount);
        shifter.shift_op.connect(shift_op);
        let shift_result = shifter.result;

        let pc = c.reg("pc", UInt(width), io.clk);
        let pc_plus4 = (pc + c.uint(4, width)).bits(width - 1, 0);
        let branch_target = (pc + imm_b).bits(width - 1, 0);
        let jalr_target = alu_result & !c.uint(1, width);
        let jump_target = mux_case(
            branch_target,
            &[(is_jal, alu_result), (is_jalr, jalr_target)],
        );
        let branch_cond = mux_case(
            c.uint(0, 1),
            &[
                (is_branch & funct3.eq(c.uint(0, 3)), alu_zero),
                (is_branch & funct3.eq(c.uint(1, 3)), !alu_zero),
                (is_branch & funct3.eq(c.uint(4, 3)), alu_less),
                (is_branch & funct3.eq(c.uint(5, 3)), !alu_less),
                (is_branch & funct3.eq(c.uint(6, 3)), alu_less),
                (is_branch & funct3.eq(c.uint(7, 3)), !alu_less),
            ],
        );
        let next_pc = mux_case(
            pc_plus4,
            &[
                (is_branch & branch_cond, branch_target),
                (is_jal | is_jalr, jump_target),
            ],
        );

        let byte_offset = alu_result.bits(1, 0);
        let shifted = io.read_data >> (byte_offset << 3u32);
        let load_byte = sign_extend(shifted.bits(7, 0), width);
        let load_byte_u = c.uint(0, 24).cat(shifted.bits(7, 0));
        let load_half = sign_extend(shifted.bits(15, 0), width);
        let load_half_u = c.uint(0, 16).cat(shifted.bits(15, 0));
        let load_value = mux_case(
            shifted,
            &[
                (funct3.eq(c.uint(0, 3)), load_byte),
                (funct3.eq(c.uint(1, 3)), load_half),
                (funct3.eq(c.uint(4, 3)), load_byte_u),
                (funct3.eq(c.uint(5, 3)), load_half_u),
            ],
        );

        let store_shifted = (rf.rdata2 << (byte_offset << 3u32)).bits(width - 1, 0);
        let write_data = mux_case(
            rf.rdata2,
            &[
                (funct3.eq(c.uint(0, 3)), store_shifted),
                (funct3.eq(c.uint(1, 3)), store_shifted),
            ],
        );
        let strb_base = mux_case(
            c.uint(15, 4),
            &[
                (funct3.eq(c.uint(0, 3)), c.uint(1, 4)),
                (funct3.eq(c.uint(1, 3)), c.uint(3, 4)),
            ],
        );
        let write_strb = (strb_base << byte_offset).bits(3, 0);

        let wb_from_mux = mux_case(
            alu_result,
            &[
                (wb_sel.eq(c.uint(1, 2)), load_value),
                (wb_sel.eq(c.uint(2, 2)), pc_plus4),
                (wb_sel.eq(c.uint(3, 2)), imm_u),
            ],
        );
        let wb_value = shift_sel.mux(shift_result, wb_from_mux);

        let rf_wen = c.wire("RF_wen", Bool);
        let rf_waddr = c.wire("RF_waddr", UInt(5));
        let rf_wdata = c.wire("RF_wdata", UInt(width));
        rf_wen.connect(reg_write);
        rf_waddr.connect(rd);
        rf_wdata.connect(wb_value);
        rf.wen.connect(rf_wen);
        rf.waddr.connect(rf_waddr);
        rf.wdata.connect(rf_wdata);

        c.when(io.rst, || pc.connect(c.uint(0, width)))
            .otherwise(|| pc.connect(next_pc));

        io.pc.connect(pc);
        io.address.connect(alu_result);
        io.mem_write.connect(is_store);
        io.write_data.connect(write_data);
        io.write_strb.connect(write_strb);
        io.mem_read.connect(is_load);
    }
}
