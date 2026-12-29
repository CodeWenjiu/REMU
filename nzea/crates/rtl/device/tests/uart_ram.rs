use nzea::{
    Circuit, Generator, Interface,
    Type::{Bool, Clock, UInt},
    interface,
};
use nzea_test::{lower, simulate};
use rtl_common::fabric::LiteBus;
use rtl_device::{LocalRam, Uart, UartRx};

#[test]
fn uart_register_file_and_transmit() {
    let uart = Uart::new(32, 4, 1, 1000, 100);
    simulate(
        &uart.elaborate(),
        &uart.module_name(),
        r#"
module tb;
  reg clock = 0, reset_n = 0;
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
  wire boundary_txd;
  Uart dut(.*);

  task tick;
    begin #1 clock = 1; #1 clock = 0; end
  endtask

  task bus_access(
    input [31:0] addr,
    input [31:0] wdata,
    input wen,
    input [3:0] wstrb,
    input [3:0] user,
    input id,
    input [31:0] expected,
    input check_expected
  );
    begin
      bus_req_bits_addr = addr;
      bus_req_bits_wdata = wdata;
      bus_req_bits_wen = wen;
      bus_req_bits_wstrb = wstrb;
      bus_req_bits_user = user;
      bus_req_bits_id = id;
      bus_req_valid = 1;
      bus_resp_ready = 0;
      while (bus_req_ready !== 1'b1) tick();
      tick();
      bus_req_valid = 0;
      while (bus_resp_valid !== 1'b1) tick();
      if (bus_resp_bits_user !== user || bus_resp_bits_id !== id)
        $fatal(1, "response tag mismatch address %h", addr);
      if (check_expected && bus_resp_bits_data !== expected)
        $fatal(1, "read %h got %h expected %h", addr, bus_resp_bits_data, expected);
      bus_resp_ready = 1;
      tick();
      bus_resp_ready = 0;
    end
  endtask

  task check_tx_bit(input expected);
    begin
      repeat (11) tick();
      if (boundary_txd !== expected)
        $fatal(1, "txd expected %b got %b", expected, boundary_txd);
    end
  endtask

  initial begin
    repeat (2) tick();
    if (bus_resp_valid !== 1'b0 || boundary_txd !== 1'b1)
      $fatal(1, "reset state");
    reset_n = 1;
    tick();

    bus_access(32'h0, 0, 0, 0, 4'h3, 1'b1, 32'h0300_0000, 1);
    bus_access(32'h4, 32'h0000_0008, 1, 4'hf, 4'h1, 1'b0, 0, 0);
    bus_access(32'h4, 0, 0, 0, 4'h2, 1'b1, 32'h0000_c008, 1);
    bus_access(32'h1, 32'h0000_5500, 1, 4'h2, 4'h2, 1'b1, 0, 0);
    bus_access(32'h0, 0, 0, 0, 4'h3, 1'b0, 32'h0300_5500, 1);

    bus_access(32'h0, 32'h0000_005a, 1, 4'h1, 4'h1, 1'b1, 0, 0);
    bus_access(32'h5, 0, 0, 0, 4'h2, 1'b0, 32'h0000_4008, 1);
    repeat (120) tick();
    bus_access(32'h5, 0, 0, 0, 4'h3, 1'b1, 32'h0000_c008, 1);

    bus_access(32'h0, 32'h0000_00a5, 1, 4'h1, 4'h1, 1'b1, 0, 0);
    if (boundary_txd !== 1'b0) $fatal(1, "missing start bit");
    repeat (5) tick();
    if (boundary_txd !== 1'b0) $fatal(1, "start bit ended early");
    check_tx_bit(1'b1);
    check_tx_bit(1'b0);
    check_tx_bit(1'b1);
    check_tx_bit(1'b0);
    check_tx_bit(1'b0);
    check_tx_bit(1'b1);
    check_tx_bit(1'b0);
    check_tx_bit(1'b1);
    check_tx_bit(1'b1);
    check_tx_bit(1'b1);
    $display("BEHAVIOR_PASS uart");
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn uart_rx_receives_bytes() {
    let rx = UartRx::new(1000, 50);
    simulate(
        &rx.elaborate(),
        &rx.module_name(),
        r#"
module tb;
  reg clock = 0, reset_n = 0, rxd = 1;
  wire [7:0] data;
  wire valid;
  integer got_count = 0;
  reg [7:0] got_data = 0;
  UartRx dut(.*);

  task tick;
    begin
      #1 clock = 1;
      #1;
      if (valid === 1'b1) begin
        got_data = data;
        got_count = got_count + 1;
      end
      clock = 0;
    end
  endtask

  task send_bit(input b);
    begin rxd = b; repeat (21) tick(); end
  endtask

  task send_byte(input [7:0] b);
    integer i;
    begin
      send_bit(1'b0);
      for (i = 0; i < 8; i = i + 1) send_bit(b[i]);
      send_bit(1'b1);
      rxd = 1;
    end
  endtask

  initial begin
    repeat (2) tick();
    if (valid !== 1'b0 || got_count !== 0) $fatal(1, "reset state");
    reset_n = 1;
    repeat (3) tick();
    send_byte(8'ha5);
    repeat (4) tick();
    if (got_count !== 1 || got_data !== 8'ha5)
      $fatal(1, "first byte count %0d data %h", got_count, got_data);
    send_byte(8'h3c);
    repeat (4) tick();
    if (got_count !== 2 || got_data !== 8'h3c)
      $fatal(1, "second byte count %0d data %h", got_count, got_data);
    $display("BEHAVIOR_PASS uart_rx");
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn local_ram_reads_writes_and_masks_bytes() {
    let ram = LocalRam::new(32, 4, 1, 16);
    simulate(
        &ram.elaborate(),
        &ram.module_name(),
        r#"
module tb;
  reg clock = 0, reset_n = 0;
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
  LocalRam_32_16 dut(.*);

  task tick;
    begin #1 clock = 1; #1 clock = 0; end
  endtask

  task check_response(input [31:0] value, input [3:0] tag, input id);
    begin
      if ({bus_resp_valid, bus_resp_bits_data, bus_resp_bits_user, bus_resp_bits_id}
          !== {1'b1, value, tag, id})
        $fatal(1, "unexpected response valid=%b data=%h tag=%h id=%b",
               bus_resp_valid, bus_resp_bits_data, bus_resp_bits_user, bus_resp_bits_id);
    end
  endtask

  task write_word(
    input [31:0] addr,
    input [31:0] wdata,
    input [3:0] mask,
    input [3:0] user,
    input id
  );
    begin
      bus_req_bits_addr = addr;
      bus_req_bits_wdata = wdata;
      bus_req_bits_wen = 1;
      bus_req_bits_wstrb = mask;
      bus_req_bits_user = user;
      bus_req_bits_id = id;
      bus_req_valid = 1;
      bus_resp_ready = 0;
      #1;
      if (bus_req_ready !== 1'b1) $fatal(1, "write not ready");
      tick();
      bus_req_valid = 0;
      check_response(32'h0, user, id);
      bus_resp_ready = 1;
      tick();
      bus_resp_ready = 0;
      if (bus_resp_valid !== 1'b0) $fatal(1, "write response retained");
    end
  endtask

  task read_word(
    input [31:0] addr,
    input [3:0] user,
    input id,
    input [31:0] expected
  );
    begin
      bus_req_bits_addr = addr;
      bus_req_bits_wdata = 0;
      bus_req_bits_wen = 0;
      bus_req_bits_wstrb = 0;
      bus_req_bits_user = user;
      bus_req_bits_id = id;
      bus_req_valid = 1;
      bus_resp_ready = 0;
      #1;
      if (bus_req_ready !== 1'b1) $fatal(1, "read not ready");
      tick();
      bus_req_valid = 0;
      check_response(expected, user, id);
      bus_resp_ready = 1;
      tick();
      bus_resp_ready = 0;
      if (bus_resp_valid !== 1'b0) $fatal(1, "read response retained");
    end
  endtask

  initial begin
    repeat (2) tick();
    if (bus_req_ready !== 1'b0 || bus_resp_valid !== 1'b0)
      $fatal(1, "reset state");
    reset_n = 1;
    #1;
    if (bus_req_ready !== 1'b1) $fatal(1, "idle ready");

    write_word(32'h0000_000c, 32'h1234_5678, 4'hf, 4'h1, 1'b1);
    read_word(32'h0000_000c, 4'h2, 1'b0, 32'h1234_5678);

    write_word(32'h0000_0000, 32'h1122_3344, 4'hf, 4'h1, 1'b0);
    read_word(32'h0000_0000, 4'h2, 1'b1, 32'h1122_3344);
    write_word(32'h0000_0000, 32'haabb_ccdd, 4'b0101, 4'h3, 1'b1);
    read_word(32'h0000_0000, 4'h1, 1'b0, 32'h11bb_33dd);

    bus_req_bits_addr = 32'h0000_0000;
    bus_req_bits_wdata = 0;
    bus_req_bits_wen = 0;
    bus_req_bits_wstrb = 0;
    bus_req_bits_user = 4'h5;
    bus_req_bits_id = 1'b0;
    bus_req_valid = 1;
    bus_resp_ready = 0;
    #1;
    tick();
    bus_req_valid = 0;
    check_response(32'h11bb_33dd, 4'h5, 1'b0);
    if (bus_req_ready !== 1'b0) $fatal(1, "accepted under backpressure");
    repeat (4) begin
      tick();
      if (bus_req_ready !== 1'b0) $fatal(1, "ready under backpressure");
      check_response(32'h11bb_33dd, 4'h5, 1'b0);
    end

    reset_n = 0;
    #1;
    if (bus_req_ready !== 1'b0) $fatal(1, "ready during reset");
    tick();
    if (bus_resp_valid !== 1'b0) $fatal(1, "reset retained a response");
    reset_n = 1;
    read_word(32'h0000_0000, 4'h6, 1'b1, 32'h11bb_33dd);

    $display("BEHAVIOR_PASS local_ram");
    $finish;
  end
endmodule
"#,
    );
}

interface! {
    struct RamBankIo() {
        #[clock]
        clock: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        req_valid: Input(Bool),
        resp_ready: Input(Bool),
        addr: Input(UInt(32)),
        wdata: Input(UInt(32)),
        wen: Input(Bool),
        wstrb: Input(UInt(4)),
        user: Input(UInt(4)),
        id: Input(Bool),
        small_valid: Output(Bool),
        small_data: Output(UInt(32)),
        large_valid: Output(Bool),
        large_data: Output(UInt(32)),
    }
}

#[test]
fn local_ram_names_are_unique_across_capacities() {
    let small = LocalRam::new(32, 4, 1, 16);
    let large = LocalRam::new(32, 4, 1, 32);
    assert_eq!(small.module_name(), "LocalRam_32_16");
    assert_eq!(large.module_name(), "LocalRam_32_32");

    let c = Circuit::with_ports("RamBank", &RamBankIo::ports());
    let io = RamBankIo::bind(&c);
    let _guard = c.enter_domain(io.domain().unwrap());
    for (ram, valid, data) in [
        (&small, io.small_valid, io.small_data),
        (&large, io.large_valid, io.large_data),
    ] {
        let child = ram.instantiate(&c);
        let LiteBus { req, resp } = *child.bus;
        req.valid.connect(io.req_valid);
        req.bits.addr.connect(io.addr);
        req.bits.wdata().connect(io.wdata);
        req.bits.wen().connect(io.wen);
        req.bits.wstrb().connect(io.wstrb);
        req.bits.user.connect(io.user);
        req.bits.id.connect(io.id);
        resp.ready.connect(io.resp_ready);
        valid.connect(resp.valid);
        data.connect(resp.bits.data);
    }
    assert!(c.verify());
    let trace = c.trace();
    let instances = &trace.modules["RamBank"].instances;
    assert_eq!(instances["localram"], "LocalRam_32_16");
    assert_eq!(instances["localram_1"], "LocalRam_32_32");
    let mlir = c.mlir();
    assert!(mlir.contains("@LocalRam_32_16"));
    assert!(mlir.contains("@LocalRam_32_32"));
    let dir = lower(&c, "RamBank");
    let sv = std::fs::read_to_string(dir.path().join("design.sv")).unwrap();
    assert!(sv.contains("module LocalRam_32_16"));
    assert!(sv.contains("module LocalRam_32_32"));
}
