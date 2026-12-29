remu_macro::mod_prv!(common);

use nzea::Generator;
use rtl_core::{Xlen, back::int::Bru};

#[test]
#[ignore = "requires NZEA_CARRY_REFERENCE; see README.md"]
fn equivalent_to_reference_carry() {
    common::check(Bru);
}

#[test]
fn bru_ops_directions_targets_and_mispredict() {
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        let tb = BRU_TB.replace("XLEN_VALUE", &xlen.width().to_string());
        nzea_test::simulate(&Bru(xlen).elaborate(), Bru::NAME, &tb);
    }
}

#[test]
fn branch_decode_covers_all_opcodes_and_funct3() {
    use nzea::{BitPat, Circuit, Type::UInt, decode, interface};
    use rtl_core::back::int::BruOp::{self, *};
    interface! {
        struct BranchDecodeIo() {
            inst: Input(UInt(32)),
            op: Output(UInt(BruOp::WIDTH)),
        }
    }
    let c = Circuit::with_ports("BranchDecode", &BranchDecodeIo::ports());
    let io = BranchDecodeIo::bind(&c);
    let table = [
        (
            BitPat::new("b?????????????????_000_?????_1100111"),
            Jalr.lit(),
        ),
        (
            BitPat::new("b?????????????????_???_?????_1101111"),
            Jal.lit(),
        ),
        (
            BitPat::new("b?????????????????_000_?????_1100011"),
            Beq.lit(),
        ),
        (
            BitPat::new("b?????????????????_001_?????_1100011"),
            Bne.lit(),
        ),
        (
            BitPat::new("b?????????????????_100_?????_1100011"),
            Blt.lit(),
        ),
        (
            BitPat::new("b?????????????????_101_?????_1100011"),
            Bge.lit(),
        ),
        (
            BitPat::new("b?????????????????_110_?????_1100011"),
            Bltu.lit(),
        ),
        (
            BitPat::new("b?????????????????_111_?????_1100011"),
            Bgeu.lit(),
        ),
    ];
    io.op.connect(decode(io.inst, BruOp::WIDTH, 0, &table));
    nzea_test::simulate(
        &c,
        "BranchDecode",
        r#"
module tb;
  reg [31:0] inst;
  reg [7:0] expected;
  wire [7:0] op;
  integer i;
  BranchDecode dut(.*);
  initial begin
    for (i = 0; i < 2048; i = i + 1) begin
      inst = {{17{i[10]}}, i[9:7], {5{i[10]}}, i[6:0]};
      expected = 0;
      case (inst[6:0])
        7'h67: if (inst[14:12] == 0) expected = 1;
        7'h6f: expected = 2;
        7'h63: case (inst[14:12])
          0: expected = 4;
          1: expected = 8;
          4, 5, 6, 7: expected = 1 << inst[14:12];
        endcase
      endcase
      #1;
      if (op !== expected) $fatal(1, "inst=%h op=%h expected=%h", inst, op, expected);
    end
    $display("BEHAVIOR_PASS decode");
    $finish;
  end
endmodule
"#,
    );
}

const BRU_TB: &str = r#"`timescale 1ns/1ps
module tb;
  localparam integer XLEN = XLEN_VALUE;
  reg [7:0] input_op;
  reg [XLEN-1:0] input_base, input_offset, input_rs1, input_rs2, input_predicted, input_fall_through, input_jalr_sum;
  reg input_fall_mismatch;
  wire taken, mispredict;
  wire [XLEN-1:0] next_pc, target;
  reg [XLEN-1:0] psum, jsum, expTarget, expNext;
  reg signed [XLEN-1:0] s1, s2;
  reg expTaken, expMis;
  reg [63:0] rng;
  integer op, cases;
  Bru dut(.*);

  task fail(input [8*16-1:0] what);
    begin
      $display("FAIL %0s op=%b base=%h off=%h rs1=%h rs2=%h pred=%h fall=%h fm=%b js=%h",
               what, input_op, input_base, input_offset, input_rs1, input_rs2, input_predicted, input_fall_through, input_fall_mismatch, input_jalr_sum);
      $display("got t=%b m=%b npc=%h tgt=%h exp t=%b m=%b npc=%h tgt=%h",
               taken, mispredict, next_pc, target, expTaken, expMis, expNext, expTarget);
      $fatal(1);
    end
  endtask

  task check_op(input integer op);
    begin
      input_op = 8'b1 << op;
      psum = input_base + input_offset;
      jsum = input_rs1 + input_offset;
      s1 = input_rs1; s2 = input_rs2;
      case (op)
        0, 1: expTaken = 1'b1;
        2: expTaken = input_rs1 == input_rs2;
        3: expTaken = input_rs1 != input_rs2;
        4: expTaken = s1 < s2;
        5: expTaken = s1 >= s2;
        6: expTaken = input_rs1 < input_rs2;
        7: expTaken = input_rs1 >= input_rs2;
      endcase
      expTarget = op == 0 ? input_jalr_sum : psum;
      expTarget[0] = 1'b0;
      expNext = expTaken ? expTarget : input_fall_through;
      if (!expTaken) expMis = input_fall_mismatch;
      else expMis = input_predicted[0] |
        (op == 0 ? input_predicted[XLEN-1:1] != jsum[XLEN-1:1] :
                   input_predicted[XLEN-1:1] != psum[XLEN-1:1]);
      #1;
      if (taken !== expTaken) fail("taken");
      if (mispredict !== expMis) fail("mispredict");
      if (target !== expTarget) fail("target");
      if (next_pc !== expNext) fail("next_pc");
    end
  endtask

  task check_all; for (op = 0; op < 8; op = op + 1) check_op(op); endtask

  task next_rand;
    begin rng = rng ^ (rng << 13); rng = rng ^ (rng >> 7); rng = rng ^ (rng << 17); end
  endtask

  initial begin
    rng = 64'h9e3779b97f4a7c15;
    input_base = {XLEN{1'b1}} - 1; input_offset = 2; input_rs1 = {XLEN{1'b1}}; input_rs2 = {XLEN{1'b1}};
    input_jalr_sum = {XLEN{1'b1}}; input_predicted = 0; input_fall_through = 64'h5a5a5a5a_5a5a5a5a; input_fall_mismatch = 1;
    check_all();
    input_base = 0; input_offset = 0; input_jalr_sum = 0; input_predicted = 0; input_fall_through = 64'h01234567_89abcdef; input_fall_mismatch = 0;
    input_rs1 = 0; input_rs2 = 0; check_all();
    input_rs1 = 1; input_rs2 = 0; check_all(); input_rs1 = 0; input_rs2 = 1; check_all();
    input_rs1 = {XLEN{1'b1}}; input_rs2 = 0; check_all(); input_rs1 = 0; input_rs2 = {XLEN{1'b1}}; check_all();
    input_rs1 = {XLEN{1'b1}}; input_rs2 = {XLEN{1'b1}} - 1; check_all();
    input_rs1 = {1'b1, {(XLEN-1){1'b0}}}; input_rs2 = {1'b0, {(XLEN-1){1'b1}}}; check_all();
    input_rs1 = {1'b0, {(XLEN-1){1'b1}}}; input_rs2 = {1'b1, {(XLEN-1){1'b0}}}; check_all();
    input_base = 1; input_offset = 0; input_rs1 = 1; input_rs2 = 0; input_jalr_sum = 0; input_predicted = 1; input_fall_through = 64'h55; check_all();
    input_predicted = 2; check_all();
    input_offset = 1; check_all();
    input_base = 64'h100; input_offset = 64'h20; input_rs1 = 64'h300; input_rs2 = 64'h400;
    input_jalr_sum = 64'h777; input_fall_through = 64'h999; input_fall_mismatch = 1;
    input_predicted = 64'h120; check_all(); input_predicted = 64'h320; check_all();
    for (cases = 0; cases < 1024; cases = cases + 1) begin
      next_rand(); input_base = rng; next_rand(); input_offset = rng;
      next_rand(); input_rs1 = rng; next_rand(); input_rs2 = rng;
      next_rand(); input_predicted = rng; next_rand(); input_fall_through = rng;
      next_rand(); input_jalr_sum = rng; next_rand(); input_fall_mismatch = rng[0];
      next_rand(); op = rng % 8;
      if ((cases & 3) != 3) begin
        input_predicted = (op == 0 ? input_rs1 : input_base) + input_offset;
        input_predicted[0] = cases[0];
        if (cases[1]) input_predicted[1] = ~input_predicted[1];
      end
      check_op(op);
    end
    $display("BEHAVIOR_PASS bru");
    $finish;
  end
endmodule
"#;
