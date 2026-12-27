use nzea::Type::UInt;

pub(super) fn predecode<'a>(
    domain: nzea::Domain<'a>,
    mode: crate::Predecode,
    inst: nzea::Value<'a>,
    pc: nzea::Value<'a>,
    predicted_taken: nzea::Value<'a>,
    accept: nzea::Value<'a>,
    flush: nzea::Value<'a>,
) -> (nzea::Value<'a>, nzea::Value<'a>) {
    let c = domain.circuit();
    let width = pc.width();
    let (use_jal, use_pair) = match mode {
        crate::Predecode::Off => (false, false),
        crate::Predecode::Jal => (true, false),
        crate::Predecode::Pair => (false, true),
        crate::Predecode::Both => (true, true),
    };
    let op = inst.bits(6, 0);
    let jal_offset = inst
        .bit(31)
        .as_sint()
        .pad(width - 20)
        .as_uint()
        .cat(inst.bits(19, 12))
        .cat(inst.bit(20))
        .cat(inst.bits(30, 21))
        .cat(c.uint(0, 1));
    let direct = op.eq(c.uint(0x6f, 7)) & jal_offset.neq(c.uint(4, width));
    let (paired, pair_base) = if use_pair {
        let pending = domain.reg_init("pending", c.uint(0, 1));
        let rd = domain.reg("rd", UInt(5));
        let base = domain.reg("base", UInt(width));
        let dest = inst.bits(11, 7);
        let upper = inst.bits(31, 12).as_sint().pad(width - 12).as_uint();
        let high_width = width - 12;
        let high = (pc.bits(width - 1, 12) + upper).bits(high_width - 1, 0);
        let auipc = high.cat(pc.bits(11, 0));
        c.when(accept, || {
            pending.connect(op.eq(c.uint(0x17, 7)) & dest.neq(c.uint(0, 5)));
            rd.connect(dest);
            base.connect(auipc);
        });
        c.when(flush, || pending.connect(c.uint(0, 1)));
        let match_pair = pending
            & op.eq(c.uint(0x67, 7))
            & inst.bits(14, 12).eq(c.uint(0, 3))
            & inst.bits(19, 15).eq(rd);
        (match_pair, base)
    } else {
        (c.uint(0, 1), pc)
    };
    let jump = if use_jal { direct | paired } else { paired };
    let offset = inst.bits(31, 20).as_sint().pad(width).as_uint();
    let jal_target = if use_jal {
        (pc + jal_offset).bits(width - 1, 0)
    } else {
        c.uint(0, width)
    };
    let pair_target = if use_pair {
        let sum = (pair_base + offset).bits(width - 1, 0);
        sum.bits(width - 1, 1).cat(c.uint(0, 1))
    } else {
        c.uint(0, width)
    };
    let target = if use_jal && use_pair {
        direct.mux(jal_target, pair_target)
    } else if use_jal {
        jal_target
    } else {
        pair_target
    };
    let steer = jump & !predicted_taken;
    (steer, target)
}

#[cfg(test)]
mod tests {
    use super::predecode;
    use nzea::{
        Circuit, Generator, Port,
        Type::{Bool, Clock, UInt},
        interface,
    };

    interface! {
        struct PredecodeIo(width: u32) {
            clock: Input(Clock),
            reset_n as "resetN": Input(Bool),
            inst: Input(UInt(32)),
            pc: Input(UInt(width)),
            predicted_taken: Input(Bool),
            accept: Input(Bool),
            flush: Input(Bool),
            steer: Output(Bool),
            target: Output(UInt(width)),
        }
    }

    struct TestPredecode {
        width: u32,
        mode: crate::Predecode,
    }

    impl Generator for TestPredecode {
        const NAME: &'static str = "PredecodeUnit";

        fn ports(&self) -> Vec<Port<'static>> {
            PredecodeIo::ports(self.width)
        }

        fn architecture(&self, c: &Circuit) {
            let io = PredecodeIo::bind(c);
            let domain = c.domain(io.clock, !io.reset_n);
            let mode = self.mode;
            let (steer, target) = predecode(
                domain,
                mode,
                io.inst,
                io.pc,
                io.predicted_taken,
                io.accept,
                io.flush,
            );
            io.steer.connect(steer);
            io.target.connect(target);
        }
    }

    const TB: &str = r#"`timescale 1ns/1ps
module tb;
  localparam integer XLEN = XLEN_VALUE;
  localparam integer MODE = MODE_VALUE;
  localparam [XLEN-1:0] WIDE_PC = WIDE_VALUE;

  reg clock, resetN;
  reg [31:0] inst;
  reg [XLEN-1:0] pc;
  reg predicted_taken, accept, flush;
  wire steer;
  wire [XLEN-1:0] target;

  reg ref_pending;
  reg [4:0] ref_rd;
  reg [XLEN-1:0] ref_base;

  PredecodeUnit dut(.*);

  function automatic [31:0] enc_auipc(input [4:0] rd, input [19:0] field);
    enc_auipc = {field, rd, 7'h17};
  endfunction

  function automatic [31:0] enc_jal(input [4:0] rd, input [31:0] off);
    enc_jal = {off[20], off[10:1], off[11], off[19:12], rd, 7'h6f};
  endfunction

  function automatic [31:0] enc_jalr(
    input [4:0] rd,
    input [4:0] rs1,
    input [2:0] funct3,
    input [11:0] imm
  );
    enc_jalr = {imm, rs1, funct3, rd, 7'h67};
  endfunction

  function automatic [31:0] enc_addi(input [4:0] rd, input [4:0] rs1, input [11:0] imm);
    enc_addi = {imm, rs1, 3'b000, rd, 7'h13};
  endfunction

  function automatic [XLEN-1:0] jal_offset(input [31:0] i);
    jal_offset = {{(XLEN-20){i[31]}}, i[19:12], i[20], i[30:21], 1'b0};
  endfunction

  function automatic [XLEN-1:0] jalr_offset(input [31:0] i);
    jalr_offset = {{(XLEN-12){i[31]}}, i[31:20]};
  endfunction

  function automatic [XLEN-1:0] auipc_value(input [XLEN-1:0] cur_pc, input [31:0] i);
    reg [XLEN-1:0] upper;
    begin
      upper = {{(XLEN-20){i[31]}}, i[31:12]};
      auipc_value = cur_pc + (upper << 12);
    end
  endfunction

  task check_outputs;
    reg use_jal, use_pair, direct, paired, jump, exp_steer;
    reg [XLEN-1:0] joff, off, jal_tgt, pair_tgt, exp_target, sum;
    begin
      use_jal = (MODE == 1) || (MODE == 3);
      use_pair = (MODE == 2) || (MODE == 3);
      joff = jal_offset(inst);
      direct = (inst[6:0] == 7'h6f) && (joff != {{(XLEN-3){1'b0}}, 3'b100});
      paired = use_pair && ref_pending && (inst[6:0] == 7'h67)
            && (inst[14:12] == 3'b000) && (inst[19:15] == ref_rd);
      jump = use_jal ? (direct || paired) : paired;
      exp_steer = jump && !predicted_taken;
      jal_tgt = pc + joff;
      off = jalr_offset(inst);
      sum = ref_base + off;
      pair_tgt = {sum[XLEN-1:1], 1'b0};
      if (use_jal && use_pair) exp_target = direct ? jal_tgt : pair_tgt;
      else if (use_jal) exp_target = jal_tgt;
      else if (use_pair) exp_target = pair_tgt;
      else exp_target = 0;
      if (steer !== exp_steer) begin
        $display("FAIL steer xlen=%0d mode=%0d inst=%h pc=%h pred=%b accept=%b flush=%b got=%b exp=%b",
                 XLEN, MODE, inst, pc, predicted_taken, accept, flush, steer, exp_steer);
        $fatal(1);
      end
      if (target !== exp_target) begin
        $display("FAIL target xlen=%0d mode=%0d inst=%h pc=%h pred=%b accept=%b flush=%b got=%h exp=%h",
                 XLEN, MODE, inst, pc, predicted_taken, accept, flush, target, exp_target);
        $fatal(1);
      end
    end
  endtask

  task tick;
    begin
      if (accept && (MODE == 2 || MODE == 3)) begin
        ref_rd = inst[11:7];
        ref_base = auipc_value(pc, inst);
      end
      if (!resetN) ref_pending = 0;
      else if (MODE == 2 || MODE == 3) begin
        if (flush) ref_pending = 0;
        else if (accept) ref_pending = (inst[6:0] == 7'h17) && (inst[11:7] != 0);
      end
      clock = 1; #1; clock = 0; #1;
    end
  endtask

  task cycle(
    input [31:0] next_inst,
    input [XLEN-1:0] next_pc,
    input next_predicted,
    input next_accept,
    input next_flush
  );
    begin
      inst = next_inst;
      pc = next_pc;
      predicted_taken = next_predicted;
      accept = next_accept;
      flush = next_flush;
      #1;
      check_outputs();
      tick();
    end
  endtask

  initial begin
    clock = 0; resetN = 0;
    inst = 0; pc = 0; predicted_taken = 0; accept = 0; flush = 0;
    ref_pending = 0; ref_rd = 0; ref_base = 0;
    #1; clock = 1; #1; clock = 0; #1;
    resetN = 1;
    inst = enc_auipc(5'd0, 20'h0); pc = 0; predicted_taken = 0; accept = 1; flush = 0;
    tick();

    cycle(enc_jal(5'd1, 32'h0000_0040), 32'h0000_1000, 0, 1, 0);
    cycle(enc_jal(5'd1, 32'h0000_0004), 32'h0000_2000, 0, 1, 0);
    cycle(enc_jal(5'd2, 32'hffff_fff0), WIDE_PC, 0, 1, 0);
    cycle(enc_jal(5'd1, 32'h0000_0010), 32'h0000_3000, 1, 1, 0);
    cycle(enc_addi(5'd1, 5'd2, 12'h7ff), 32'h0000_4000, 0, 1, 0);

    cycle(enc_auipc(5'd5, 20'h00001), 32'h0000_1000, 0, 1, 0);
    cycle(enc_jalr(5'd0, 5'd5, 3'b000, 12'h010), 32'h0000_5000, 0, 0, 0);
    cycle(enc_jalr(5'd0, 5'd6, 3'b000, 12'h010), 32'h0000_5004, 0, 0, 0);
    cycle(enc_jalr(5'd0, 5'd5, 3'b000, 12'hff1), 32'h0000_5008, 0, 1, 0);
    cycle(enc_jalr(5'd0, 5'd5, 3'b000, 12'h000), 32'h0000_500c, 0, 0, 0);

    cycle(enc_auipc(5'd7, 20'h00002), 32'h0000_0100, 0, 1, 0);
    cycle(enc_jalr(5'd0, 5'd6, 3'b000, 12'h000), 32'h0000_6000, 0, 1, 0);
    cycle(enc_jalr(5'd0, 5'd7, 3'b000, 12'h000), 32'h0000_6004, 0, 0, 0);

    cycle(enc_auipc(5'd0, 20'h00003), 32'h0000_0000, 0, 1, 0);
    cycle(enc_jalr(5'd0, 5'd0, 3'b000, 12'h000), 32'h0000_7000, 0, 0, 0);

    cycle(enc_auipc(5'd8, 20'h00004), 32'h0000_0000, 0, 1, 0);
    cycle(enc_jalr(5'd0, 5'd8, 3'b001, 12'h000), 32'h0000_8000, 0, 0, 0);
    cycle(enc_jalr(5'd0, 5'd8, 3'b000, 12'h000), 32'h0000_8004, 0, 1, 0);

    cycle(enc_auipc(5'd13, 20'h00000), 32'h0000_3001, 0, 1, 0);
    cycle(enc_jalr(5'd0, 5'd13, 3'b000, 12'h000), 32'h0000_0000, 1, 0, 0);
    cycle(enc_jalr(5'd0, 5'd13, 3'b000, 12'h000), 32'h0000_0000, 0, 0, 0);

    cycle(enc_auipc(5'd9, 20'h00005), 32'h0000_0000, 0, 1, 0);
    cycle(enc_addi(5'd0, 5'd0, 12'h7ff), 32'h0000_9000, 0, 0, 1);
    cycle(enc_jalr(5'd0, 5'd9, 3'b000, 12'h000), 32'h0000_9004, 0, 0, 0);

    cycle(enc_auipc(5'd10, 20'h00006), 32'h0000_0000, 0, 1, 0);
    cycle(enc_auipc(5'd11, 20'h00007), 32'h0000_2000, 0, 1, 1);
    cycle(enc_jalr(5'd0, 5'd11, 3'b000, 12'h000), 32'h0000_a000, 0, 0, 0);

    cycle(enc_auipc(5'd12, 20'h00000), WIDE_PC + 1, 0, 1, 0);
    cycle(enc_jalr(5'd0, 5'd12, 3'b000, 12'hff8), 32'h0000_0000, 0, 1, 0);

    cycle(enc_auipc(5'd14, 20'hfffff), WIDE_PC + 5, 0, 1, 0);
    cycle(enc_jalr(5'd0, 5'd14, 3'b000, 12'h000), 32'h0000_0000, 0, 0, 0);

    $display("BEHAVIOR_PASS predecode");
    $finish;
  end
endmodule
"#;

    fn testbench(width: u32, mode: u32) -> String {
        let wide = if width == 64 {
            "64'h0000_0001_0000_0004"
        } else {
            "32'h0000_0004"
        };
        TB.replace("XLEN_VALUE", &width.to_string())
            .replace("MODE_VALUE", &mode.to_string())
            .replace("WIDE_VALUE", wide)
    }

    #[test]
    fn directed_predecode_for_rv32_and_rv64() {
        for width in [32u32, 64] {
            for (code, mode) in [
                (0u32, crate::Predecode::Off),
                (1, crate::Predecode::Jal),
                (2, crate::Predecode::Pair),
                (3, crate::Predecode::Both),
            ] {
                let design = TestPredecode { width, mode }.elaborate();
                let tb = testbench(width, code);
                nzea_test::simulate(&design, TestPredecode::NAME, &tb);
            }
        }
    }
}
