remu_macro::mod_prv!(common);

use nzea::Generator;
use rtl_core::{
    Xlen,
    back::int::{Alu, AluStyle},
};

#[test]
fn alu_ops_match_isa_semantics() {
    for (style, compact) in [
        (AluStyle::Carry, 0),
        (AluStyle::Compact, 1),
        (AluStyle::Fast, 0),
    ] {
        for xlen in [Xlen::Rv32, Xlen::Rv64] {
            let tb = ALU_TB
                .replace("XLEN_VALUE", &xlen.width().to_string())
                .replace("COMPACT_VALUE", &compact.to_string());
            let design = match style {
                AluStyle::Carry => Alu(xlen).elaborate(),
                style => Alu(xlen).with_style(style).elaborate(),
            };
            nzea_test::simulate(&design, Alu::NAME, &tb);
        }
    }
}

#[test]
#[ignore = "requires NZEA_CARRY_REFERENCE; see README.md"]
fn equivalent_to_reference_carry() {
    common::check(Alu);
}

const ALU_TB: &str = r#"`timescale 1ns/1ps
module tb;
  localparam integer XLEN = XLEN_VALUE;
  localparam integer COMPACT = COMPACT_VALUE;
  localparam integer OPW = (XLEN == 64) ? 15 : 10;
  localparam integer SHAMT = (XLEN == 64) ? 6 : 5;
  reg [OPW-1:0] input_op;
  reg [XLEN-1:0] input_a, input_b;
  wire [XLEN-1:0] data, sum;
  reg [XLEN-1:0] a, b, exp, sum_exp;
  reg signed [XLEN-1:0] sa, sb;
  reg signed [31:0] sw;
  reg [31:0] w;
  reg [63:0] rng;
  integer opi, sh, cases;
  Alu dut(.*);

  function automatic [XLEN-1:0] sext32(input [31:0] v);
    sext32 = $signed(v);
  endfunction

  task fail(input [8*32-1:0] label);
    begin
      $display("FAIL op=%b a=%h b=%h %0s data=%h exp=%h sum=%h exp_sum=%h",
               input_op, input_a, input_b, label, data, exp, sum, sum_exp);
      $fatal(1);
    end
  endtask

  task check_op(input integer opi, input [XLEN-1:0] av, input [XLEN-1:0] bv);
    begin
      input_op = 0;
      input_op[opi] = 1'b1;
      input_a = av;
      input_b = bv;
      sa = av;
      sb = bv;
      sum_exp = av + bv;
      if (COMPACT && (opi == 1 || opi == 8 || opi == 9 || (XLEN == 64 && opi == 11)))
        sum_exp = av - bv;
      case (opi)
        0: exp = av + bv;
        1: exp = av - bv;
        2: exp = av & bv;
        3: exp = av | bv;
        4: exp = av ^ bv;
        5: exp = av << bv[SHAMT-1:0];
        6: exp = av >> bv[SHAMT-1:0];
        7: exp = sa >>> bv[SHAMT-1:0];
        8: exp = sa < sb;
        9: exp = av < bv;
        10: begin w = av[31:0] + bv[31:0]; exp = sext32(w); end
        11: begin w = av[31:0] - bv[31:0]; exp = sext32(w); end
        12: begin w = av[31:0] << bv[4:0]; exp = sext32(w); end
        13: begin w = av[31:0] >> bv[4:0]; exp = sext32(w); end
        14: begin sw = av[31:0]; sw = sw >>> bv[4:0]; exp = sext32(sw); end
        default: exp = 0;
      endcase
      #1;
      if (data !== exp) fail("data");
      if (sum !== sum_exp) fail("sum");
    end
  endtask

  task check_zero(input [XLEN-1:0] av, input [XLEN-1:0] bv);
    begin
      input_op = 0;
      input_a = av;
      input_b = bv;
      sum_exp = av + bv;
      exp = 0;
      #1;
      if (data !== 0) fail("zero data");
      if (sum !== sum_exp) fail("zero sum");
    end
  endtask

  task check_pair(input [XLEN-1:0] av, input [XLEN-1:0] bv);
    integer op;
    begin
      for (op = 0; op < OPW; op = op + 1) check_op(op, av, bv);
    end
  endtask

  task next_rand;
    begin
      rng = rng ^ (rng << 13);
      rng = rng ^ (rng >> 7);
      rng = rng ^ (rng << 17);
    end
  endtask

  initial begin
    input_op = 0; input_a = 0; input_b = 0;
    rng = 64'h9e3779b97f4a7c15;

    check_zero(0, 0);
    check_zero({XLEN{1'b1}}, 1);
    check_zero({1'b1, {(XLEN-1){1'b0}}}, {XLEN{1'b1}});

    check_pair(0, 0);
    check_pair(0, 1);
    check_pair(1, 1);
    check_pair({XLEN{1'b1}}, 1);
    check_pair({XLEN{1'b1}}, {XLEN{1'b1}});
    check_pair({1'b0, {(XLEN-1){1'b1}}}, 1);
    check_pair({1'b1, {(XLEN-1){1'b0}}}, 1);
    check_pair({1'b1, {(XLEN-1){1'b0}}}, {XLEN{1'b1}});
    check_pair({XLEN{1'b1}}, {1'b1, {(XLEN-1){1'b0}}});
    check_pair(64'hAAAAAAAA_AAAAAAAA, 64'h55555555_55555555);
    check_pair(64'h00000000_80000000, 64'h00000000_00000001);
    check_pair(64'hFFFFFFFF_7FFFFFFF, 64'h00000001_00000000);
    check_pair(64'hFFFFFFFF_80000000, 64'h00000000_FFFFFFFF);
    check_pair(64'h00000001_00000000, 64'h00000000_FFFFFFFF);

    for (sh = 0; sh < XLEN; sh = sh + 1) begin
      b = {XLEN{1'b1}};
      b[SHAMT-1:0] = sh;
      for (opi = 5; opi <= 7; opi = opi + 1) begin
        a = {1'b0, {(XLEN-1){1'b1}}};
        check_op(opi, a, b);
        a = {1'b1, {(XLEN-1){1'b0}}};
        check_op(opi, a, b);
      end
    end

    if (XLEN == 64) begin
      input_op = 15'h0410;
      input_a = 64'hffff_ffff_0000_0001;
      input_b = 0;
      #1;
      if (data !== 1 || sum !== input_a) $fatal(1, "word mode must also mask XOR input");
      for (sh = 0; sh < 32; sh = sh + 1) begin
        b = {XLEN{1'b1}};
        b[4:0] = sh;
        check_op(12, 64'hFFFFFFFF_80000001, b);
        check_op(13, 64'h00000000_80000001, b);
        check_op(14, 64'h00000000_80000001, b);
        check_op(14, 64'hFFFFFFFF_7FFFFFFE, b);
      end
    end

    for (cases = 0; cases < 1024; cases = cases + 1) begin
      next_rand();
      a = rng;
      next_rand();
      b = rng;
      check_pair(a, b);
      if ((cases & 127) == 0) check_zero(a, b);
    end

    $display("BEHAVIOR_PASS alu");
    $finish;
  end
endmodule
"#;
