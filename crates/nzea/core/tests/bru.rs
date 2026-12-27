mod common;

use nzea::Generator;
use nzea_core::{Xlen, back::int::Bru};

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
    use nzea::{BitPat, Circuit, Port::*, Type::UInt, decode};
    use nzea_core::back::int::BruOp::{self, *};
    let c = Circuit::with_ports(
        "BranchDecode",
        &[Input("inst", UInt(32)), Output("op", UInt(BruOp::WIDTH))],
    );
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
    c.signal("op")
        .connect(decode(&c, c.signal("inst"), BruOp::WIDTH, 0, &table));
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
  reg [7:0] in_op;
  reg [XLEN-1:0] in_base, in_offset, in_rs1, in_rs2, in_predNextPc, in_fallThrough, in_jalrSum;
  reg in_fallMismatch;
  wire taken, mispredict;
  wire [XLEN-1:0] nextPc, target;
  reg [XLEN-1:0] psum, jsum, expTarget, expNext;
  reg signed [XLEN-1:0] s1, s2;
  reg expTaken, expMis;
  reg [63:0] rng;
  integer op, cases;
  Bru dut(.*);

  task fail(input [8*16-1:0] what);
    begin
      $display("FAIL %0s op=%b base=%h off=%h rs1=%h rs2=%h pred=%h fall=%h fm=%b js=%h",
               what, in_op, in_base, in_offset, in_rs1, in_rs2, in_predNextPc, in_fallThrough, in_fallMismatch, in_jalrSum);
      $display("got t=%b m=%b npc=%h tgt=%h exp t=%b m=%b npc=%h tgt=%h",
               taken, mispredict, nextPc, target, expTaken, expMis, expNext, expTarget);
      $fatal(1);
    end
  endtask

  task check_op(input integer op);
    begin
      in_op = 8'b1 << op;
      psum = in_base + in_offset;
      jsum = in_rs1 + in_offset;
      s1 = in_rs1; s2 = in_rs2;
      case (op)
        0, 1: expTaken = 1'b1;
        2: expTaken = in_rs1 == in_rs2;
        3: expTaken = in_rs1 != in_rs2;
        4: expTaken = s1 < s2;
        5: expTaken = s1 >= s2;
        6: expTaken = in_rs1 < in_rs2;
        7: expTaken = in_rs1 >= in_rs2;
      endcase
      expTarget = op == 0 ? in_jalrSum : psum;
      expTarget[0] = 1'b0;
      expNext = expTaken ? expTarget : in_fallThrough;
      if (!expTaken) expMis = in_fallMismatch;
      else expMis = in_predNextPc[0] |
        (op == 0 ? in_predNextPc[XLEN-1:1] != jsum[XLEN-1:1] :
                   in_predNextPc[XLEN-1:1] != psum[XLEN-1:1]);
      #1;
      if (taken !== expTaken) fail("taken");
      if (mispredict !== expMis) fail("mispredict");
      if (target !== expTarget) fail("target");
      if (nextPc !== expNext) fail("nextPc");
    end
  endtask

  task check_all; for (op = 0; op < 8; op = op + 1) check_op(op); endtask

  task next_rand;
    begin rng = rng ^ (rng << 13); rng = rng ^ (rng >> 7); rng = rng ^ (rng << 17); end
  endtask

  initial begin
    rng = 64'h9e3779b97f4a7c15;
    in_base = {XLEN{1'b1}} - 1; in_offset = 2; in_rs1 = {XLEN{1'b1}}; in_rs2 = {XLEN{1'b1}};
    in_jalrSum = {XLEN{1'b1}}; in_predNextPc = 0; in_fallThrough = 64'h5a5a5a5a_5a5a5a5a; in_fallMismatch = 1;
    check_all();
    in_base = 0; in_offset = 0; in_jalrSum = 0; in_predNextPc = 0; in_fallThrough = 64'h01234567_89abcdef; in_fallMismatch = 0;
    in_rs1 = 0; in_rs2 = 0; check_all();
    in_rs1 = 1; in_rs2 = 0; check_all(); in_rs1 = 0; in_rs2 = 1; check_all();
    in_rs1 = {XLEN{1'b1}}; in_rs2 = 0; check_all(); in_rs1 = 0; in_rs2 = {XLEN{1'b1}}; check_all();
    in_rs1 = {XLEN{1'b1}}; in_rs2 = {XLEN{1'b1}} - 1; check_all();
    in_rs1 = {1'b1, {(XLEN-1){1'b0}}}; in_rs2 = {1'b0, {(XLEN-1){1'b1}}}; check_all();
    in_rs1 = {1'b0, {(XLEN-1){1'b1}}}; in_rs2 = {1'b1, {(XLEN-1){1'b0}}}; check_all();
    in_base = 1; in_offset = 0; in_rs1 = 1; in_rs2 = 0; in_jalrSum = 0; in_predNextPc = 1; in_fallThrough = 64'h55; check_all();
    in_predNextPc = 2; check_all();
    in_offset = 1; check_all();
    in_base = 64'h100; in_offset = 64'h20; in_rs1 = 64'h300; in_rs2 = 64'h400;
    in_jalrSum = 64'h777; in_fallThrough = 64'h999; in_fallMismatch = 1;
    in_predNextPc = 64'h120; check_all(); in_predNextPc = 64'h320; check_all();
    for (cases = 0; cases < 1024; cases = cases + 1) begin
      next_rand(); in_base = rng; next_rand(); in_offset = rng;
      next_rand(); in_rs1 = rng; next_rand(); in_rs2 = rng;
      next_rand(); in_predNextPc = rng; next_rand(); in_fallThrough = rng;
      next_rand(); in_jalrSum = rng; next_rand(); in_fallMismatch = rng[0];
      next_rand(); op = rng % 8;
      if ((cases & 3) != 3) begin
        in_predNextPc = (op == 0 ? in_rs1 : in_base) + in_offset;
        in_predNextPc[0] = cases[0];
        if (cases[1]) in_predNextPc[1] = ~in_predNextPc[1];
      end
      check_op(op);
    end
    $display("BEHAVIOR_PASS bru");
    $finish;
  end
endmodule
"#;
