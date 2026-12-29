use nzea::Generator;
use nzea_test::simulate;
use rtl_device::RamFabricSlave;

#[test]
fn ram_fabric_crosses_async_clocks() {
    run_ram(7);
}

#[test]
fn ram_fabric_preserves_ten_cycle_response() {
    run_ram(5);
}

fn run_ram(half_period: u32) {
    let ram = RamFabricSlave {
        width: 32,
        bytes: 64,
        user_width: 4,
        id_width: 1,
    };
    simulate(
        &ram.elaborate(),
        &ram.module_name(),
        &r#"`timescale 1ns/1ps
module tb;
  reg clock = 0;
  reg boundary_clock = 0;
  reg reset_n = 0;
  reg bus_req_valid = 0;
  wire bus_req_ready;
  reg [31:0] bus_req_bits_addr = 0;
  reg [31:0] bus_req_bits_wdata = 0;
  reg bus_req_bits_wen = 0;
  reg [3:0] bus_req_bits_wstrb = 0;
  reg [3:0] bus_req_bits_user = 0;
  reg bus_req_bits_id = 0;
  wire bus_resp_valid;
  reg bus_resp_ready = 0;
  wire [31:0] bus_resp_bits_data;
  wire [3:0] bus_resp_bits_user;
  wire bus_resp_bits_id;

  RamFabricSlave dut(.*);

  always #5 clock = ~clock;
  always #@HALF@ boundary_clock = ~boundary_clock;
  integer age;
  always @(posedge clock) begin
    if (bus_req_valid && bus_req_ready) age <= 1;
    else if (!bus_resp_valid) age <= age + 1;
    if (@HALF@ == 5 && bus_resp_valid && age !== 10) $fatal(1, "response age %0d, expected 10", age);
  end
  initial #10000 $fatal(1, "RAM timeout");

  task issue(
    input [31:0] addr,
    input [31:0] wdata,
    input wen,
    input [3:0] wstrb,
    input [3:0] user,
    input id
  );
  begin
    @(negedge clock);
    bus_req_bits_addr = addr;
    bus_req_bits_wdata = wdata;
    bus_req_bits_wen = wen;
    bus_req_bits_wstrb = wstrb;
    bus_req_bits_user = user;
    bus_req_bits_id = id;
    bus_req_valid = 1;
    #1;
    while (bus_req_ready !== 1'b1) begin
      @(negedge clock);
      #1;
    end
    @(posedge clock);
    @(negedge clock);
    bus_req_valid = 0;
    #1;
  end
  endtask

  task expect_response(
    input [31:0] expected,
    input [3:0] user,
    input id,
    input integer hold_cycles
  );
  integer i;
  begin
    bus_resp_ready = 0;
    #1;
    while (bus_resp_valid !== 1'b1) begin
      if (bus_req_ready !== 1'b0) $fatal(1, "request ready while outstanding");
      @(negedge clock);
      #1;
    end
    if (bus_resp_bits_data !== expected)
      $fatal(1, "response data %h expected %h", bus_resp_bits_data, expected);
    if (bus_resp_bits_user !== user || bus_resp_bits_id !== id)
      $fatal(1, "response tag user=%h id=%b expected user=%h id=%b",
             bus_resp_bits_user, bus_resp_bits_id, user, id);
    for (i = 0; i < hold_cycles; i = i + 1) begin
      @(negedge clock);
      #1;
      if (bus_resp_valid !== 1'b1 || bus_resp_bits_data !== expected ||
          bus_resp_bits_user !== user || bus_resp_bits_id !== id)
        $fatal(1, "held response changed");
      if (bus_req_ready !== 1'b0) $fatal(1, "request ready under backpressure");
    end
    bus_resp_ready = 1;
    @(posedge clock);
    @(negedge clock);
    bus_resp_ready = 0;
    #1;
    if (bus_resp_valid !== 1'b0) $fatal(1, "response retained");
  end
  endtask

  task write_word(
    input [31:0] addr,
    input [31:0] wdata,
    input [3:0] wstrb,
    input [3:0] user,
    input id
  );
  begin
    issue(addr, wdata, 1'b1, wstrb, user, id);
    expect_response(32'h0, user, id, 0);
  end
  endtask

  task read_word(
    input [31:0] addr,
    input [3:0] user,
    input id,
    input [31:0] expected,
    input integer hold_cycles
  );
  begin
    issue(addr, 32'h0, 1'b0, 4'h0, user, id);
    expect_response(expected, user, id, hold_cycles);
  end
  endtask

  initial begin
    repeat (4) @(posedge clock);
    @(negedge clock);
    if (bus_resp_valid !== 1'b0) $fatal(1, "response during reset");
    reset_n = 1;
    repeat (3) @(posedge clock);

    write_word(32'h8000_0004, 32'h1122_3344, 4'hf, 4'h5, 1'b1);
    read_word(32'h8000_0004, 4'ha, 1'b0, 32'h1122_3344, 2);

    write_word(32'h8000_0004, 32'haabb_ccdd, 4'b0101, 4'h2, 1'b0);
    read_word(32'h8000_0004, 4'h7, 1'b1, 32'h11bb_33dd, 0);

    write_word(32'h8000_003c, 32'hcafe_babe, 4'hf, 4'h9, 1'b1);
    read_word(32'h8000_003c, 4'h1, 1'b0, 32'hcafe_babe, 5);

    read_word(32'h8000_0004, 4'hf, 1'b1, 32'h11bb_33dd, 0);

    $display("BEHAVIOR_PASS ram_fabric");
    $finish;
  end
endmodule
"#.replace("@HALF@", &half_period.to_string()),
    );
}
