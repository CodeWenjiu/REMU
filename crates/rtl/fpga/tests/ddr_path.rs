use nzea::Generator;
use nzea_test::{lower, simulate};
use rtl_fpga::XdcRegistry;
use rtl_fpga::memory::{DdrPath, register_xdc};

#[test]
fn ddr_path_lowers_with_reference_names() {
    let dir = lower(&DdrPath.elaborate(), "DdrPath");
    let sv = std::fs::read_to_string(dir.path().join("design.sv")).unwrap();
    let cdc = sv
        .split_once("module LiteBusCdc(")
        .unwrap()
        .1
        .split_once(");")
        .unwrap()
        .0;
    for port in ["near_clock", "near_reset_n", "far_clock", "far_reset_n"] {
        assert!(cdc.contains(port), "missing {port} in LiteBusCdc:\n{cdc}");
    }
    for name in [
        "module DdrPath",
        "module Ddr3BusAdapter",
        "nearReqPayload_addr",
        "nearReqToggle",
        "farReqSync0",
        "farReqHeld_addr",
        "farRespHeld_data",
        "farRespToggle",
        "nearRespSync0",
        "nearRespHeld_data",
    ] {
        assert!(sv.contains(name), "missing {name}:\n{sv}");
    }
}

#[test]
fn register_xdc_matches_bus_cdc_reference() {
    let mut registry = XdcRegistry::new();
    register_xdc(&mut registry);
    register_xdc(&mut registry);
    let files = registry.files();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].owner, "busCdc");
    let text = &files[0].text;
    for line in [
        "# LiteBusCdc holds each payload stable until the receiver sees the synchronized toggle.",
        "# Bound the payload delay; only the toggle paths into the synchronizers are false paths.",
        "set_multicycle_path 2 -setup -end -from [get_cells -hierarchical {*nearReqPayload_*reg*}] -to [get_cells -hierarchical {*farReqHeld_*reg*}]",
        "set_multicycle_path 1 -hold -end -from [get_cells -hierarchical {*nearReqPayload_*reg*}] -to [get_cells -hierarchical {*farReqHeld_*reg*}]",
        "set_multicycle_path 2 -setup -end -from [get_cells -hierarchical {*farRespHeld_*reg*}] -to [get_cells -hierarchical {*nearRespHeld_*reg*}]",
        "set_multicycle_path 1 -hold -end -from [get_cells -hierarchical {*farRespHeld_*reg*}] -to [get_cells -hierarchical {*nearRespHeld_*reg*}]",
        "# The reg* suffix includes replicated toggle registers, not the *_i_* logic driving them.",
        "set_property ASYNC_REG TRUE [get_cells -hierarchical {*farReqSync*_reg* *nearRespSync*_reg*}]",
        "set_false_path -from [get_cells -hierarchical {*nearReqToggle_reg*}] -to [get_cells -hierarchical {*farReqSync*}]",
        "set_false_path -from [get_cells -hierarchical {*farRespToggle_reg*}] -to [get_cells -hierarchical {*nearRespSync*}]",
    ] {
        assert!(text.contains(line), "missing XDC line {line}:\n{text}");
    }
    assert_eq!(registry.list_text(), "busCdc.xdc\n");
}

#[test]
fn ddr_path_crosses_clocks_arbitrates_and_translates_bursts() {
    simulate(
        &DdrPath.elaborate(),
        "DdrPath",
        r#"`timescale 1ns/1ps
module tb;
  reg near_clock = 0;
  reg far_clock = 0;
  always #5 near_clock = ~near_clock;
  always #2.5 far_clock = ~far_clock;

  reg near_reset_n = 0;
  reg far_reset_n = 0;
  reg core_held = 0;

  reg core_req_valid = 0;
  wire core_req_ready;
  reg [31:0] core_req_bits_addr = 0;
  reg [31:0] core_req_bits_wdata = 0;
  reg core_req_bits_wen = 0;
  reg [3:0] core_req_bits_wstrb = 0;
  reg [5:0] core_req_bits_user = 0;
  reg core_req_bits_id = 0;
  wire core_resp_valid;
  reg core_resp_ready = 0;
  wire [31:0] core_resp_bits_data;
  wire [5:0] core_resp_bits_user;
  wire core_resp_bits_id;

  reg load_req_valid = 0;
  wire load_req_ready;
  reg [31:0] load_req_bits_addr = 0;
  reg [31:0] load_req_bits_wdata = 0;
  reg load_req_bits_wen = 0;
  reg [3:0] load_req_bits_wstrb = 0;
  reg [5:0] load_req_bits_user = 0;
  reg load_req_bits_id = 0;
  wire load_resp_valid;
  reg load_resp_ready = 0;
  wire [31:0] load_resp_bits_data;
  wire [5:0] load_resp_bits_user;
  wire load_resp_bits_id;

  wire ddr_req_valid;
  reg ddr_req_ready = 0;
  wire [31:0] ddr_req_bits_addr;
  wire [127:0] ddr_req_bits_wdata;
  wire ddr_req_bits_wen;
  wire [15:0] ddr_req_bits_wstrb;
  wire ddr_req_bits_user;
  wire ddr_req_bits_id;
  reg ddr_resp_valid = 0;
  wire ddr_resp_ready;
  reg [127:0] ddr_resp_bits_data = 0;
  reg ddr_resp_bits_user = 0;
  reg ddr_resp_bits_id = 0;

  DdrPath dut(.*);

  initial #20000 $fatal(1, "DDR transaction timeout");

  task load_access(
    input [31:0] addr,
    input [31:0] wdata,
    input wen,
    input [3:0] wstrb,
    input [5:0] user,
    input id,
    input [31:0] expected
  );
  begin
    @(negedge near_clock);
    load_req_bits_addr = addr;
    load_req_bits_wdata = wdata;
    load_req_bits_wen = wen;
    load_req_bits_wstrb = wstrb;
    load_req_bits_user = user;
    load_req_bits_id = id;
    load_req_valid = 1;
    #1;
    while (load_req_ready !== 1'b1) begin
      @(negedge near_clock);
      #1;
    end
    @(posedge near_clock);
    @(negedge near_clock);
    load_req_valid = 0;
    #1;
    while (load_resp_valid !== 1'b1) begin
      @(negedge near_clock);
      #1;
    end
    if (load_resp_bits_user !== user || load_resp_bits_id !== id)
      $fatal(1, "load response tag mismatch user=%h id=%b", load_resp_bits_user, load_resp_bits_id);
    if (load_resp_bits_data !== expected)
      $fatal(1, "load read got %h expected %h", load_resp_bits_data, expected);
    load_resp_ready = 1;
    @(posedge near_clock);
    @(negedge near_clock);
    load_resp_ready = 0;
  end
  endtask

  task core_access(
    input [31:0] addr,
    input [31:0] wdata,
    input wen,
    input [3:0] wstrb,
    input [5:0] user,
    input id,
    input [31:0] expected
  );
  begin
    @(negedge near_clock);
    core_req_bits_addr = addr;
    core_req_bits_wdata = wdata;
    core_req_bits_wen = wen;
    core_req_bits_wstrb = wstrb;
    core_req_bits_user = user;
    core_req_bits_id = id;
    core_req_valid = 1;
    #1;
    while (core_req_ready !== 1'b1) begin
      @(negedge near_clock);
      #1;
    end
    @(posedge near_clock);
    @(negedge near_clock);
    core_req_valid = 0;
    #1;
    while (core_resp_valid !== 1'b1) begin
      @(negedge near_clock);
      #1;
    end
    repeat (3) begin
      @(negedge near_clock);
      if (core_resp_valid !== 1'b1 || core_resp_bits_data !== expected)
        $fatal(1, "core response lost under backpressure after reset, user=%h", user);
    end
    if (core_resp_bits_user !== user || core_resp_bits_id !== id)
      $fatal(1, "core response tag mismatch user=%h id=%b", core_resp_bits_user, core_resp_bits_id);
    if (core_resp_bits_data !== expected)
      $fatal(1, "core read got %h expected %h", core_resp_bits_data, expected);
    core_resp_ready = 1;
    @(posedge near_clock);
    @(negedge near_clock);
    core_resp_ready = 0;
  end
  endtask

  task serve_ddr(
    input [31:0] exp_addr,
    input exp_wen,
    input [127:0] exp_wdata,
    input [15:0] exp_wstrb,
    input [127:0] rdata
  );
  begin
    @(negedge far_clock);
    ddr_req_ready = 1;
    #1;
    while (ddr_req_valid !== 1'b1) begin
      @(negedge far_clock);
      #1;
    end
    if (ddr_req_bits_addr !== exp_addr)
      $fatal(1, "ddr addr got %h expected %h", ddr_req_bits_addr, exp_addr);
    if (ddr_req_bits_wen !== exp_wen)
      $fatal(1, "ddr wen got %b expected %b", ddr_req_bits_wen, exp_wen);
    if (ddr_req_bits_wdata !== exp_wdata)
      $fatal(1, "ddr wdata got %h expected %h", ddr_req_bits_wdata, exp_wdata);
    if (ddr_req_bits_wstrb !== exp_wstrb)
      $fatal(1, "ddr wstrb got %h expected %h", ddr_req_bits_wstrb, exp_wstrb);
    if (ddr_req_bits_user !== 1'b0 || ddr_req_bits_id !== 1'b0)
      $fatal(1, "ddr tag not zero: user=%b id=%b", ddr_req_bits_user, ddr_req_bits_id);
    @(posedge far_clock);
    @(negedge far_clock);
    ddr_req_ready = 0;
    ddr_resp_bits_data = rdata;
    ddr_resp_bits_user = 0;
    ddr_resp_bits_id = 0;
    ddr_resp_valid = 1;
    #1;
    if (ddr_resp_ready !== 1'b1)
      $fatal(1, "ddr response not ready");
    @(posedge far_clock);
    @(negedge far_clock);
    ddr_resp_valid = 0;
  end
  endtask

  initial begin
    repeat (3) @(posedge near_clock);
    if (ddr_req_valid !== 1'b0 || core_resp_valid !== 1'b0 || load_resp_valid !== 1'b0)
      $fatal(1, "reset outputs not idle");

    @(negedge near_clock);
    near_reset_n = 1;

    fork
      load_access(32'h8000_000c, 32'h0, 1'b0, 4'h0, 6'h3f, 1'b0, 32'hfeed_0002);
      begin
        repeat (8) @(posedge near_clock);
        @(negedge far_clock);
        far_reset_n = 1;
        serve_ddr(
          32'h0000_000c,
          1'b0,
          128'h0,
          16'h0,
          128'hfeed_0002_0000_0000_0000_0000_0000_0000
        );
      end
    join

    core_held = 1;
    repeat (3) @(negedge near_clock);
    core_held = 0;
    fork
      core_access(32'h8000_0004, 32'h1122_3344, 1'b1, 4'hf, 6'h2a, 1'b1, 32'h0);
      serve_ddr(
        32'h0000_0004,
        1'b1,
        128'h0000_0000_0000_0000_1122_3344_0000_0000,
        16'h00f0,
        128'h0
      );
    join

    fork
      core_access(32'h8000_0008, 32'h0, 1'b0, 4'h0, 6'h15, 1'b1, 32'hcafe_babe);
      serve_ddr(
        32'h0000_0008,
        1'b0,
        128'h0,
        16'h0,
        128'h0000_0000_cafe_babe_0000_0000_0000_0000
      );
    join

    fork
      core_access(32'h8000_0000, 32'h0, 1'b0, 4'h0, 6'h0a, 1'b1, 32'h0bad_f00d);
      load_access(32'h8000_000c, 32'h0, 1'b0, 4'h0, 6'h33, 1'b0, 32'hfeed_0002);
      begin
        serve_ddr(
          32'h0000_000c,
          1'b0,
          128'h0,
          16'h0,
          128'hfeed_0002_0000_0000_0000_0000_0000_0000
        );
        serve_ddr(
          32'h0000_0000,
          1'b0,
          128'h0,
          16'h0,
          128'h0000_0000_0000_0000_0000_0000_0bad_f00d
        );
      end
    join

    fork
      begin
        @(negedge near_clock);
        core_req_bits_addr = 32'h8000_0004;
        core_req_bits_wdata = 0;
        core_req_bits_wen = 0;
        core_req_bits_wstrb = 0;
        core_req_bits_user = 6'h05;
        core_req_bits_id = 1'b1;
        core_req_valid = 1;
        #1;
        while (core_req_ready !== 1'b1) begin
          @(negedge near_clock);
          #1;
        end
        @(posedge near_clock);
        @(negedge near_clock);
        core_req_valid = 0;
        core_held = 1;
        repeat (2) @(negedge near_clock);
        core_held = 0;
      end
      begin
        serve_ddr(
          32'h0000_0004,
          1'b0,
          128'h0,
          16'h0,
          128'h0000_0000_1122_3344_0000_0000_0000_0000
        );
        repeat (8) begin
          @(posedge near_clock);
          if (core_resp_valid !== 1'b0)
            $fatal(1, "stale DDR response visible to restarted core");
        end
      end
    join
    @(negedge near_clock);
    if (core_resp_valid !== 1'b0)
      $fatal(1, "held core response was not drained");

    fork
      core_access(32'h8000_0008, 32'h0, 1'b0, 4'h0, 6'h11, 1'b1, 32'h1234_5678);
      serve_ddr(
        32'h0000_0008,
        1'b0,
        128'h0,
        16'h0,
        128'h0000_0000_1234_5678_0000_0000_0000_0000
      );
    join

    @(negedge near_clock);
    near_reset_n = 0;
    far_reset_n = 0;
    #1;
    if (ddr_req_valid !== 1'b0 || core_resp_valid !== 1'b0 || load_resp_valid !== 1'b0)
      $fatal(1, "reset did not idle outputs");

    $display("BEHAVIOR_PASS ddr_path");
    $finish;
  end
endmodule
"#,
    );
}
