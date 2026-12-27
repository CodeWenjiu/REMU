use nzea::Generator;
use nzea_device::{
    BenchTimer, Clint, I2cMaster, PeripheralBridge, PeripheralBus, SifiveTestFinisher,
};

const WIDTH: u32 = 32;
const USER: u32 = 2;
const ID: u32 = 1;

#[test]
fn devices_lower_through_firtool() {
    nzea_test::lower(
        &Clint::new(WIDTH, USER, ID, 0x0200_0000, 100_000_000, 10_000_000).elaborate(),
        "Clint",
    );
    nzea_test::lower(
        &BenchTimer::new(WIDTH, USER, ID, 0x0020_0000, 0x20).elaborate(),
        "BenchTimer",
    );
    nzea_test::lower(
        &SifiveTestFinisher::new(WIDTH, USER, ID).elaborate(),
        "SifiveTestFinisher",
    );
    let bus = PeripheralBus::new(WIDTH, USER, ID, 100_000_000, 25_000_000, 1);
    nzea_test::lower(&bus.elaborate(), &bus.module_name());
    nzea_test::lower(
        &PeripheralBridge::new(WIDTH, USER, ID, 100_000_000, 25_000_000, 1).elaborate(),
        "PeripheralBridge",
    );
    let i2c = I2cMaster::new(WIDTH, USER, ID, 0x8a00_0000, 400_000, 100_000, 0x10);
    nzea_test::lower(&i2c.elaborate(), &i2c.module_name());
}

#[test]
fn clint_timer_reset_and_interrupt() {
    let design = Clint::new(WIDTH, USER, ID, 0x0200_0000, 10, 5).elaborate();
    nzea_test::simulate(&design, "Clint", CLINT_TB);
}

#[test]
fn bench_timer_counts_and_aggregates() {
    let design = BenchTimer::new(WIDTH, USER, ID, 0x0020_0000, 0x20).elaborate();
    nzea_test::simulate(&design, "BenchTimer", BENCH_TIMER_TB);
}

const CLINT_TB: &str = r#"`timescale 1ns/1ps
module tb;
  localparam [31:0] BASE = 32'h0200_0000;
  localparam [31:0] CMP_LO = BASE + 32'h4000;
  localparam [31:0] CMP_HI = BASE + 32'h4004;
  localparam [31:0] MTIME_LO = BASE + 32'hbff8;
  localparam [31:0] MTIME_HI = BASE + 32'hbffc;

  reg clock, resetN, timeResetN;
  wire bus_req_ready;
  reg bus_req_valid;
  reg [31:0] bus_req_bits_addr, bus_req_bits_wdata;
  reg bus_req_bits_wen;
  reg [3:0] bus_req_bits_wstrb;
  reg [1:0] bus_req_bits_user;
  reg bus_req_bits_id;
  reg bus_resp_ready;
  wire bus_resp_valid;
  wire [31:0] bus_resp_bits_data;
  wire [1:0] bus_resp_bits_user;
  wire bus_resp_bits_id;
  wire boundary_timer_interrupt;

  Clint dut(.*);

  always #5 clock = ~clock;

  reg [31:0] rdata;

  task access(
    input  [31:0] addr,
    input  [31:0] wdata,
    input         wen,
    output [31:0] data
  );
  begin
    @(negedge clock);
    bus_req_valid = 1'b1;
    bus_req_bits_addr = addr;
    bus_req_bits_wdata = wdata;
    bus_req_bits_wen = wen;
    bus_req_bits_wstrb = 4'hf;
    bus_req_bits_user = 2'b10;
    bus_req_bits_id = 1'b1;
    bus_resp_ready = 1'b0;
    while (!bus_req_ready) @(negedge clock);
    @(posedge clock);
    @(negedge clock);
    bus_req_valid = 1'b0;
    while (!bus_resp_valid) @(negedge clock);
    data = bus_resp_bits_data;
    if (bus_resp_bits_user !== 2'b10 || bus_resp_bits_id !== 1'b1)
      $fatal(1, "response metadata mismatch");
    bus_resp_ready = 1'b1;
    @(posedge clock);
    @(negedge clock);
    bus_resp_ready = 1'b0;
  end
  endtask

  reg [31:0] r1, r2, r3, r4, now;

  initial begin
    clock = 1'b0;
    resetN = 1'b0;
    timeResetN = 1'b0;
    bus_req_valid = 1'b0;
    bus_req_bits_addr = 32'h0;
    bus_req_bits_wdata = 32'h0;
    bus_req_bits_wen = 1'b0;
    bus_req_bits_wstrb = 4'h0;
    bus_req_bits_user = 2'b0;
    bus_req_bits_id = 1'b0;
    bus_resp_ready = 1'b0;

    repeat (2) @(posedge clock);
    @(negedge clock);
    resetN = 1'b1;
    repeat (2) @(posedge clock);

    access(MTIME_LO, 32'h0, 1'b0, rdata);
    if (rdata !== 32'h0)
      $fatal(1, "mtime not held in reset: %h", rdata);

    @(negedge clock);
    timeResetN = 1'b1;
    repeat (10) @(posedge clock);
    access(MTIME_LO, 32'h0, 1'b0, r1);
    if (r1 === 32'h0)
      $fatal(1, "mtime did not advance");
    repeat (10) @(posedge clock);
    access(MTIME_LO, 32'h0, 1'b0, r2);
    if (r2 <= r1)
      $fatal(1, "mtime did not advance: %h then %h", r1, r2);

    @(negedge clock);
    resetN = 1'b0;
    repeat (8) @(posedge clock);
    @(negedge clock);
    resetN = 1'b1;
    access(MTIME_LO, 32'h0, 1'b0, r3);
    if (r3 <= r2)
      $fatal(1, "core reset cleared mtime: %h then %h", r2, r3);

    @(negedge clock);
    timeResetN = 1'b0;
    repeat (2) @(posedge clock);
    access(MTIME_LO, 32'h0, 1'b0, r4);
    if (r4 !== 32'h0)
      $fatal(1, "time reset did not clear mtime: %h", r4);
    @(negedge clock);
    timeResetN = 1'b1;
    repeat (4) @(posedge clock);

    access(CMP_HI, 32'h0, 1'b1, rdata);
    access(CMP_LO, 32'h0, 1'b1, rdata);
    repeat (3) @(posedge clock);
    #1;
    if (boundary_timer_interrupt !== 1'b1)
      $fatal(1, "timer interrupt not raised for deadline zero");

    access(CMP_LO, 32'hffff_ffff, 1'b1, rdata);
    access(CMP_HI, 32'hffff_ffff, 1'b1, rdata);
    repeat (3) @(posedge clock);
    #1;
    if (boundary_timer_interrupt !== 1'b0)
      $fatal(1, "timer interrupt not cleared for max deadline");

    access(CMP_LO, 32'h0, 1'b0, rdata);
    if (rdata !== 32'hffff_ffff)
      $fatal(1, "mtimecmp low readback: %h", rdata);
    access(CMP_HI, 32'h0, 1'b0, rdata);
    if (rdata !== 32'hffff_ffff)
      $fatal(1, "mtimecmp high readback: %h", rdata);

    access(MTIME_LO, 32'h0, 1'b0, now);
    access(CMP_HI, 32'h0, 1'b1, rdata);
    access(CMP_LO, now + 32'd32, 1'b1, rdata);
    repeat (120) @(posedge clock);
    #1;
    if (boundary_timer_interrupt !== 1'b1)
      $fatal(1, "timer interrupt did not fire at future deadline");

    access(CMP_HI, 32'h1, 1'b1, rdata);
    access(CMP_LO, 32'h0, 1'b1, rdata);
    repeat (3) @(posedge clock);
    #1;
    if (boundary_timer_interrupt !== 1'b0)
      $fatal(1, "timer interrupt not masked by high compare word");

    $display("BEHAVIOR_PASS clint");
    $finish;
  end
endmodule
"#;

const BENCH_TIMER_TB: &str = r#"`timescale 1ns/1ps
module tb;
  localparam [31:0] BASE = 32'h0020_0000;
  localparam [31:0] START = BASE + 32'h0;
  localparam [31:0] STOP = BASE + 32'h4;
  localparam [31:0] STEPS = BASE + 32'h8;
  localparam [31:0] LAST = BASE + 32'hc;
  localparam [31:0] MAX = BASE + 32'h10;
  localparam [31:0] MIN = BASE + 32'h14;
  localparam [31:0] SUM = BASE + 32'h18;

  reg clock, resetN;
  wire bus_req_ready;
  reg bus_req_valid;
  reg [31:0] bus_req_bits_addr, bus_req_bits_wdata;
  reg bus_req_bits_wen;
  reg [3:0] bus_req_bits_wstrb;
  reg [1:0] bus_req_bits_user;
  reg bus_req_bits_id;
  reg bus_resp_ready;
  wire bus_resp_valid;
  wire [31:0] bus_resp_bits_data;
  wire [1:0] bus_resp_bits_user;
  wire bus_resp_bits_id;

  BenchTimer dut(.*);

  always #5 clock = ~clock;

  task access(
    input  [31:0] addr,
    input  [31:0] wdata,
    input         wen,
    output [31:0] data
  );
  begin
    @(negedge clock);
    bus_req_valid = 1'b1;
    bus_req_bits_addr = addr;
    bus_req_bits_wdata = wdata;
    bus_req_bits_wen = wen;
    bus_req_bits_wstrb = 4'hf;
    bus_req_bits_user = 2'b01;
    bus_req_bits_id = 1'b0;
    bus_resp_ready = 1'b0;
    while (!bus_req_ready) @(negedge clock);
    @(posedge clock);
    @(negedge clock);
    bus_req_valid = 1'b0;
    while (!bus_resp_valid) @(negedge clock);
    data = bus_resp_bits_data;
    if (bus_resp_bits_user !== 2'b01 || bus_resp_bits_id !== 1'b0)
      $fatal(1, "response metadata mismatch");
    bus_resp_ready = 1'b1;
    @(posedge clock);
    @(negedge clock);
    bus_resp_ready = 1'b0;
  end
  endtask

  task write_reg(input [31:0] addr, input [31:0] data);
    reg [31:0] unused;
  begin
    access(addr, data, 1'b1, unused);
    if (unused !== 32'h0)
      $fatal(1, "write response was %h", unused);
  end
  endtask

  reg [31:0] r, steps, last1, last2, maxv, minv, sumv;

  initial begin
    clock = 1'b0;
    resetN = 1'b0;
    bus_req_valid = 1'b0;
    bus_req_bits_addr = 32'h0;
    bus_req_bits_wdata = 32'h0;
    bus_req_bits_wen = 1'b0;
    bus_req_bits_wstrb = 4'h0;
    bus_req_bits_user = 2'b0;
    bus_req_bits_id = 1'b0;
    bus_resp_ready = 1'b0;

    repeat (2) @(posedge clock);
    @(negedge clock);
    resetN = 1'b1;
    repeat (2) @(posedge clock);

    write_reg(START, 32'h0);
    repeat (6) @(posedge clock);
    write_reg(STOP, 32'h0);

    access(STEPS, 32'h0, 1'b0, steps);
    access(LAST, 32'h0, 1'b0, r);
    if (steps !== 32'h0 || r !== 32'h0)
      $fatal(1, "warmup pair was recorded: steps=%h last=%h", steps, r);
    access(MIN, 32'h0, 1'b0, r);
    if (r !== 32'hffff_ffff)
      $fatal(1, "warmup min changed: %h", r);
    access(SUM, 32'h0, 1'b0, r);
    if (r !== 32'h0)
      $fatal(1, "warmup sum changed: %h", r);

    write_reg(START, 32'h0);
    repeat (8) @(posedge clock);
    write_reg(STOP, 32'h0);
    access(STEPS, 32'h0, 1'b0, steps);
    access(LAST, 32'h0, 1'b0, last1);
    access(MAX, 32'h0, 1'b0, maxv);
    access(MIN, 32'h0, 1'b0, minv);
    access(SUM, 32'h0, 1'b0, sumv);
    if (steps !== 32'd1 || last1 === 32'h0)
      $fatal(1, "first interval wrong: steps=%h last=%h", steps, last1);
    if (maxv !== last1 || minv !== last1 || sumv !== last1)
      $fatal(1, "first interval aggregates wrong: last=%h max=%h min=%h sum=%h",
             last1, maxv, minv, sumv);

    write_reg(START, 32'h0);
    repeat (24) @(posedge clock);
    write_reg(STOP, 32'h0);
    access(STEPS, 32'h0, 1'b0, steps);
    access(LAST, 32'h0, 1'b0, last2);
    access(MAX, 32'h0, 1'b0, maxv);
    access(MIN, 32'h0, 1'b0, minv);
    access(SUM, 32'h0, 1'b0, sumv);
    if (steps !== 32'd2)
      $fatal(1, "second interval steps=%h", steps);
    if (last2 <= last1)
      $fatal(1, "second interval not longer: %h then %h", last1, last2);
    if (maxv !== last2 || minv !== last1 || sumv !== last1 + last2)
      $fatal(1, "second interval aggregates wrong: last=%h max=%h min=%h sum=%h",
             last2, maxv, minv, sumv);

    access(START, 32'h0, 1'b0, r);
    if (r !== 32'h0)
      $fatal(1, "read START nonzero: %h", r);
    access(STOP, 32'h0, 1'b0, r);
    if (r !== 32'h0)
      $fatal(1, "read STOP nonzero: %h", r);
    access(BASE + 32'h1c, 32'h0, 1'b0, r);
    if (r !== 32'h0)
      $fatal(1, "read +0x1c nonzero: %h", r);

    $display("BEHAVIOR_PASS bench_timer");
    $finish;
  end
endmodule
"#;
