remu_macro::mod_prv!(common);

use nzea::Generator;
use rtl_core::{Xlen, back::int::IntPath};

#[test]
#[ignore = "requires NZEA_CARRY_REFERENCE; see README.md"]
fn equivalent_to_reference_carry() {
    common::check(IntPath);
}

#[test]
fn int_path_rv32_rv64_directed() {
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        let tb = TB.replace("XLEN_VALUE", &xlen.width().to_string());
        nzea_test::simulate(&IntPath(xlen).elaborate(), "IntPath", &tb);
    }
}

const TB: &str = r#"`timescale 1ns/1ps
module tb;
  localparam integer XLEN = XLEN_VALUE;
  localparam integer PAYLOAD = (XLEN == 64) ? 15 : 10;
  localparam integer OPW = PAYLOAD + 2;
  localparam [1:0] TAG_ALU = 2'd0, TAG_BRU = 2'd1, TAG_SYSU = 2'd2, TAG_BAD = 2'd3;
  reg clock, reset_n, mem_drained;
  reg path_issue_valid, path_issue_first;
  reg [XLEN-1:0] path_issue_bits_pc, path_issue_bits_next_pc;
  reg [1:0] path_issue_bits_pht_count;
  reg path_issue_bits_backend;
  reg [OPW-1:0] path_issue_bits_op;
  reg [4:0] path_issue_bits_rd_index;
  reg path_issue_bits_jalr_pop;
  reg [2:0] path_issue_bits_csr_type;
  reg [XLEN-1:0] path_issue_bits_src_0, path_issue_bits_src_1, path_issue_bits_src_2;
  wire path_done;
  wire [XLEN-1:0] path_result_data, path_result_next_pc;
  wire [2:0] path_result_csr_type;
  wire [XLEN-1:0] path_result_csr_data;
  wire path_result_is_mmio, path_result_is_mret, path_csr_offer_valid;
  wire [2:0] path_csr_offer_bits_csr_type;
  wire [XLEN-1:0] path_csr_offer_bits_data;
  wire redirect_valid;
  wire [XLEN-1:0] redirect_next_pc;
  wire bp_update_valid;
  wire [XLEN-1:0] bp_update_bits_pc;
  wire bp_update_bits_taken;
  wire [XLEN-1:0] bp_update_bits_target;
  wire [1:0] bp_update_bits_pht_count;

  reg [1:0] tag;
  reg [PAYLOAD-1:0] payload, alu_op;
  reg [7:0] bru_op;
  reg [3:0] sysu_op;
  reg [XLEN-1:0] fall, psum, jsum, bru_raw, bru_target, bru_next, alu_data, sysu_data;
  reg [XLEN-1:0] exp_data, exp_next, exp_csr_data, exp_offer_data, exp_redirect_next;
  reg [2:0] exp_csr_type, exp_offer_type;
  reg bru_taken, bru_mis, pc_mis, jalr_mis, fall_mis, leaves, csr_rw, sysu_write, csr_we;
  reg exp_done, exp_mret, exp_offer_valid, exp_is_mmio, exp_redirect_valid;
  reg signed [XLEN-1:0] ss0, ss2;
  IntPath dut(.*);

  always #5 clock = ~clock;

  function [OPW-1:0] make_op(input [1:0] t, input [PAYLOAD-1:0] p);
    begin make_op = {t, p}; end
  endfunction

  task fail(input [8*24-1:0] what);
    begin
      $display("FAIL %0s op=%b pc=%h next=%h src0=%h src1=%h src2=%h csr=%0d valid=%b first=%b md=%b",
               what, path_issue_bits_op, path_issue_bits_pc, path_issue_bits_next_pc,
               path_issue_bits_src_0, path_issue_bits_src_1, path_issue_bits_src_2,
               path_issue_bits_csr_type, path_issue_valid, path_issue_first, mem_drained);
      $display("got done=%b data=%h npc=%h ct=%0d cd=%h mret=%b ov=%b ot=%0d od=%h rv=%b rn=%h",
               path_done, path_result_data, path_result_next_pc, path_result_csr_type,
               path_result_csr_data, path_result_is_mret, path_csr_offer_valid,
               path_csr_offer_bits_csr_type, path_csr_offer_bits_data, redirect_valid, redirect_next_pc);
      $display("exp done=%b data=%h npc=%h ct=%0d cd=%h mret=%b ov=%b ot=%0d od=%h rv=%b rn=%h",
               exp_done, exp_data, exp_next, exp_csr_type, exp_csr_data, exp_mret,
               exp_offer_valid, exp_offer_type, exp_offer_data, exp_redirect_valid, exp_redirect_next);
      $fatal(1);
    end
  endtask

  task check_bp_valid(input expected);
    begin if (bp_update_valid !== expected) fail("bp_valid"); end
  endtask

  task check_bp_bits(input [XLEN-1:0] pc, input [XLEN-1:0] target, input taken, input [1:0] count);
    begin
      if (bp_update_bits_pc !== pc) fail("bp_pc");
      if (bp_update_bits_target !== target) fail("bp_target");
      if (bp_update_bits_taken !== taken) fail("bp_taken");
      if (bp_update_bits_pht_count !== count) fail("bp_count");
    end
  endtask

  task check_comb;
    begin
      tag = path_issue_bits_op[OPW-1:OPW-2];
      payload = path_issue_bits_op[PAYLOAD-1:0];
      alu_op = payload;
      bru_op = path_issue_bits_op[7:0];
      sysu_op = path_issue_bits_op[3:0];
      fall = path_issue_bits_pc + 4;
      psum = path_issue_bits_pc + path_issue_bits_src_1;
      jsum = path_issue_bits_src_0 + path_issue_bits_src_1;
      ss0 = path_issue_bits_src_0;
      ss2 = path_issue_bits_src_2;
      bru_taken = 1'b0;
      if (bru_op[0] || bru_op[1]) bru_taken = 1'b1;
      else if (bru_op[2]) bru_taken = path_issue_bits_src_0 == path_issue_bits_src_2;
      else if (bru_op[3]) bru_taken = path_issue_bits_src_0 != path_issue_bits_src_2;
      else if (bru_op[4]) bru_taken = ss0 < ss2;
      else if (bru_op[5]) bru_taken = ss0 >= ss2;
      else if (bru_op[6]) bru_taken = path_issue_bits_src_0 < path_issue_bits_src_2;
      else if (bru_op[7]) bru_taken = path_issue_bits_src_0 >= path_issue_bits_src_2;
      bru_raw = bru_op[0] ? jsum : psum;
      bru_target = bru_raw;
      bru_target[0] = 1'b0;
      pc_mis = path_issue_bits_next_pc[XLEN-1:1] != psum[XLEN-1:1];
      jalr_mis = path_issue_bits_next_pc[XLEN-1:1] != jsum[XLEN-1:1];
      fall_mis = path_issue_bits_next_pc != fall;
      bru_mis = bru_taken ? (path_issue_bits_next_pc[0] | (bru_op[0] ? jalr_mis : pc_mis)) : fall_mis;
      bru_next = bru_taken ? bru_target : fall;
      alu_data = 0;
      if (alu_op[0]) alu_data = path_issue_bits_src_0 + path_issue_bits_src_1;
      else if (alu_op[1]) alu_data = path_issue_bits_src_0 - path_issue_bits_src_1;
      case (sysu_op)
        0, 3: sysu_data = path_issue_bits_src_0;
        1, 4: sysu_data = path_issue_bits_src_1 | path_issue_bits_src_0;
        2, 5: sysu_data = path_issue_bits_src_1 & ~path_issue_bits_src_0;
        default: sysu_data = 0;
      endcase
      leaves = path_issue_bits_csr_type != 0;
      csr_rw = sysu_op == 1 || sysu_op == 2 || sysu_op == 4 || sysu_op == 5;
      sysu_write = leaves && (csr_rw ? (path_issue_bits_src_0 != 0) : 1'b1);
      exp_done = path_issue_valid && (tag != TAG_BAD) &&
        (!((tag == TAG_SYSU) && (sysu_op == 8)) || mem_drained);
      exp_data = tag == TAG_ALU ? alu_data : (tag == TAG_SYSU ? path_issue_bits_src_1 : fall);
      exp_next = (tag == TAG_BRU && bru_taken) ? bru_target : fall;
      csr_we = (tag == TAG_SYSU) && sysu_write;
      exp_csr_type = csr_we ? path_issue_bits_csr_type : 3'h0;
      exp_csr_data = csr_we ? sysu_data : {XLEN{1'b0}};
      exp_mret = (tag == TAG_SYSU) && (sysu_op == 9);
      exp_offer_valid = (tag == TAG_SYSU) && leaves;
      exp_offer_type = path_issue_bits_csr_type;
      exp_offer_data = sysu_data;
      exp_is_mmio = 1'b0;
      exp_redirect_valid = path_issue_valid && path_issue_first && (tag == TAG_BRU) && bru_mis;
      exp_redirect_next = bru_next;
      #1;
      if (path_done !== exp_done) fail("done");
      if (path_result_data !== exp_data) fail("data");
      if (path_result_next_pc !== exp_next) fail("next_pc");
      if (path_result_csr_type !== exp_csr_type) fail("csr_type");
      if (path_result_csr_data !== exp_csr_data) fail("csr_data");
      if (path_result_is_mmio !== exp_is_mmio) fail("is_mmio");
      if (path_result_is_mret !== exp_mret) fail("is_mret");
      if (path_csr_offer_valid !== exp_offer_valid) fail("offer_valid");
      if (path_csr_offer_bits_csr_type !== exp_offer_type) fail("offer_type");
      if (path_csr_offer_bits_data !== exp_offer_data) fail("offer_data");
      if (redirect_valid !== exp_redirect_valid) fail("redirect_valid");
      if (redirect_next_pc !== exp_redirect_next) fail("redirect_next");
    end
  endtask

  initial begin
    clock = 0; reset_n = 0; mem_drained = 0;
    path_issue_valid = 0; path_issue_first = 0;
    path_issue_bits_pc = 0; path_issue_bits_next_pc = 0; path_issue_bits_pht_count = 0;
    path_issue_bits_backend = 0; path_issue_bits_op = 0; path_issue_bits_rd_index = 0;
    path_issue_bits_jalr_pop = 0; path_issue_bits_csr_type = 0;
    path_issue_bits_src_0 = 0; path_issue_bits_src_1 = 0; path_issue_bits_src_2 = 0;
    @(posedge clock); #1;
    check_bp_valid(0);
    @(negedge clock); reset_n = 1;

    path_issue_valid = 1; path_issue_first = 1;
    path_issue_bits_pc = 64'h100; path_issue_bits_next_pc = 1;
    path_issue_bits_pht_count = 2'b11;
    path_issue_bits_op = make_op(TAG_BRU, 8'h01);
    path_issue_bits_csr_type = 0;
    path_issue_bits_src_0 = {XLEN{1'b1}} - 1; path_issue_bits_src_1 = 5; path_issue_bits_src_2 = 0;
    check_comb();
    check_bp_valid(0);
    @(posedge clock); #1;
    check_bp_valid(1);
    check_bp_bits(64'h100, 2, 1'b1, 2'b11);

    @(negedge clock);
    path_issue_first = 0;
    check_comb();
    check_bp_valid(1);
    check_bp_bits(64'h100, 2, 1'b1, 2'b11);
    @(posedge clock); #1;
    check_bp_valid(0);
    check_bp_bits(64'h100, 2, 1'b1, 2'b11);

    @(negedge clock);
    path_issue_valid = 1; path_issue_first = 1;
    path_issue_bits_pc = 64'h200; path_issue_bits_next_pc = 64'h240;
    path_issue_bits_pht_count = 2'b01;
    path_issue_bits_op = make_op(TAG_BRU, 8'h04);
    path_issue_bits_src_0 = 64'h55; path_issue_bits_src_1 = 64'h40; path_issue_bits_src_2 = 64'h55;
    check_comb();
    check_bp_valid(0);
    @(posedge clock); #1;
    check_bp_valid(1);
    check_bp_bits(64'h200, 64'h240, 1'b1, 2'b01);

    @(negedge clock);
    reset_n = 0;
    check_comb();
    check_bp_valid(1);
    check_bp_bits(64'h200, 64'h240, 1'b1, 2'b01);
    @(posedge clock); #1;
    check_bp_valid(0);
    check_bp_bits(64'h200, 64'h240, 1'b1, 2'b01);
    @(negedge clock);
    reset_n = 1; path_issue_valid = 0; path_issue_first = 0;
    @(posedge clock); #1;
    check_bp_valid(0);
    check_bp_bits(64'h200, 64'h240, 1'b1, 2'b01);

    @(negedge clock);
    path_issue_valid = 1; path_issue_first = 1;
    path_issue_bits_pc = 64'h300; path_issue_bits_next_pc = 0;
    path_issue_bits_op = make_op(TAG_ALU, 1);
    path_issue_bits_src_0 = {XLEN{1'b1}}; path_issue_bits_src_1 = 1; path_issue_bits_src_2 = 0;
    check_comb();
    check_bp_valid(0);
    @(posedge clock); #1;
    check_bp_valid(0);
    check_bp_bits(64'h200, 64'h240, 1'b1, 2'b01);

    @(negedge clock);
    path_issue_bits_pc = 64'h340;
    path_issue_bits_op = make_op(TAG_ALU, 2);
    path_issue_bits_src_0 = 0; path_issue_bits_src_1 = 1;
    check_comb();
    @(posedge clock); #1;
    check_bp_valid(0);
    check_bp_bits(64'h200, 64'h240, 1'b1, 2'b01);

    @(negedge clock);
    path_issue_bits_pc = 64'h400; path_issue_bits_next_pc = 0;
    path_issue_bits_op = make_op(TAG_SYSU, 1);
    path_issue_bits_csr_type = 3'd5;
    path_issue_bits_src_0 = 0; path_issue_bits_src_1 = 64'hA5A5A5A5_A5A5A5A5; path_issue_bits_src_2 = 0;
    check_comb();
    path_issue_bits_op = make_op(TAG_SYSU, 2);
    check_comb();
    path_issue_bits_op = make_op(TAG_SYSU, 1);
    path_issue_bits_src_0 = 64'h0F0F0F0F_0F0F0F0F;
    check_comb();
    @(posedge clock); #1;
    check_bp_valid(0);

    @(negedge clock);
    path_issue_bits_op = make_op(TAG_SYSU, 0);
    path_issue_bits_src_0 = 0;
    check_comb();
    @(posedge clock); #1;

    @(negedge clock);
    mem_drained = 0;
    path_issue_bits_pc = 64'h500;
    path_issue_bits_op = make_op(TAG_SYSU, 9);
    path_issue_bits_csr_type = 0;
    path_issue_bits_src_0 = 0; path_issue_bits_src_1 = 64'h12345678_9ABCDEF0;
    check_comb();
    @(posedge clock); #1;

    @(negedge clock);
    path_issue_bits_pc = 64'h540;
    path_issue_bits_op = make_op(TAG_SYSU, 8);
    mem_drained = 0;
    check_comb();
    mem_drained = 1;
    check_comb();
    @(posedge clock); #1;

    @(negedge clock);
    path_issue_bits_op = make_op(TAG_BAD, 0);
    path_issue_bits_csr_type = 3'd5;
    path_issue_bits_next_pc = 0;
    path_issue_bits_src_0 = 1; path_issue_bits_src_1 = 2; path_issue_bits_src_2 = 3;
    check_comb();
    @(posedge clock); #1;
    check_bp_valid(0);
    check_bp_bits(64'h200, 64'h240, 1'b1, 2'b01);

    @(negedge clock);
    path_issue_valid = 0; path_issue_first = 1;
    path_issue_bits_pc = 64'h600; path_issue_bits_next_pc = 1;
    path_issue_bits_op = make_op(TAG_BRU, 8'h01);
    path_issue_bits_csr_type = 0;
    path_issue_bits_src_0 = 7; path_issue_bits_src_1 = 8; path_issue_bits_src_2 = 0;
    check_comb();
    check_bp_valid(0);
    @(posedge clock); #1;
    check_bp_valid(0);
    check_bp_bits(64'h200, 64'h240, 1'b1, 2'b01);

    $display("BEHAVIOR_PASS int_path");
    $finish;
  end
endmodule
"#;
