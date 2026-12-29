use nzea::Generator;
use nzea_test::simulate;
use rtl_fpga::boot::{Blinkers, BootDdr};

#[test]
fn boot_ddr_loads_program_and_releases_hold() {
    let boot = BootDdr {
        clock_hz: 1000,
        line_hz: 50,
    };
    simulate(
        &boot.elaborate(),
        "BootDdr",
        r#"
module tb;
  reg clock = 0, reset_n = 0, rxd = 1;
  wire boot_hold_n;
  wire load_req_valid;
  reg load_req_ready = 1;
  wire [31:0] load_req_bits_addr;
  wire [31:0] load_req_bits_wdata;
  wire load_req_bits_wen;
  wire [3:0] load_req_bits_wstrb;
  wire [5:0] load_req_bits_user;
  wire load_req_bits_id;
  reg load_resp_valid = 0;
  wire load_resp_ready;
  reg [31:0] load_resp_bits_data = 0;
  reg [5:0] load_resp_bits_user = 0;
  reg load_resp_bits_id = 0;

  reg [31:0] written_addr [0:7];
  reg [31:0] written_data [0:7];
  reg [3:0] written_strb [0:7];
  reg written_wen [0:7];
  reg [5:0] written_user [0:7];
  reg written_id [0:7];
  integer writes = 0;

  BootDdr dut(.*);

  always @(posedge clock or negedge reset_n) begin
    if (!reset_n) begin
      load_resp_valid <= 0;
      writes <= 0;
    end else if (load_req_valid && load_req_ready) begin
      written_addr[writes] <= load_req_bits_addr;
      written_data[writes] <= load_req_bits_wdata;
      written_strb[writes] <= load_req_bits_wstrb;
      written_wen[writes] <= load_req_bits_wen;
      written_user[writes] <= load_req_bits_user;
      written_id[writes] <= load_req_bits_id;
      writes <= writes + 1;
      load_resp_valid <= 1;
    end else if (load_resp_valid && load_resp_ready) begin
      load_resp_valid <= 0;
    end
  end

  task tick;
    begin
      #1 clock = 1;
      #1 clock = 0;
      #1;
    end
  endtask

  task send_bit(input b);
    begin
      rxd = b;
      repeat (21) tick();
    end
  endtask

  task send_byte(input [7:0] b);
    integer i;
    begin
      send_bit(1'b0);
      for (i = 0; i < 8; i = i + 1) send_bit(b[i]);
      send_bit(1'b1);
      rxd = 1'b1;
    end
  endtask

  task send_word(input [31:0] w);
    begin
      send_byte(w[7:0]);
      send_byte(w[15:8]);
      send_byte(w[23:16]);
      send_byte(w[31:24]);
    end
  endtask

  integer i;
  initial begin
    repeat (2) tick();
    if (boot_hold_n !== 1'b0 || load_req_valid !== 1'b0)
      $fatal(1, "reset state");
    reset_n = 1;
    repeat (3) tick();

    send_byte(8'h55);
    send_word(32'hb007_b007);
    send_word(32'h8000_0000);
    send_word(32'd2);
    send_word(32'h1234_5678);
    send_word(32'hdead_beef);

    repeat (40) tick();
    if (boot_hold_n !== 1'b1) $fatal(1, "hold not released");
    if (writes !== 2) $fatal(1, "writes %0d", writes);
    for (i = 0; i < 2; i = i + 1) begin
      if (written_addr[i] !== 32'h8000_0000 + i * 4)
        $fatal(1, "addr %0d = %h", i, written_addr[i]);
      if (written_strb[i] !== 4'hf || written_wen[i] !== 1'b1 ||
          written_user[i] !== 6'h0 || written_id[i] !== 1'b0)
        $fatal(1, "write metadata %0d", i);
    end
    if (written_data[0] !== 32'h1234_5678 ||
        written_data[1] !== 32'hdead_beef)
      $fatal(1, "data %h %h", written_data[0], written_data[1]);

    send_word(32'hb007_b007);
    send_word(32'h8000_0100);
    repeat (20) tick();
    if (boot_hold_n !== 1'b0) $fatal(1, "frame did not hold core");
    send_word(32'd0);
    repeat (30) tick();
    if (writes !== 2) $fatal(1, "reset-only frame wrote %0d", writes);
    if (boot_hold_n !== 1'b1) $fatal(1, "hold not restored");

    reset_n = 0;
    #1;
    if (boot_hold_n !== 1'b0 || load_req_valid !== 1'b0)
      $fatal(1, "async reset did not drop hold");

    $display("BEHAVIOR_PASS boot_ddr");
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn blinkers_pwm_and_independent_resets() {
    simulate(
        &Blinkers.elaborate(),
        "Blinkers",
        r#"
module tb;
  reg clock50 = 0, reset_n50 = 0;
  reg clock100 = 0, reset_n100 = 0;
  reg finished = 0;
  wire led1, led2;

  Blinkers dut(.*);

  task tick50;
    begin
      #1 clock50 = 1;
      #1 clock50 = 0;
      #1;
    end
  endtask

  task tick100;
    begin
      #1 clock100 = 1;
      #1 clock100 = 0;
      #1;
    end
  endtask

  initial begin
    repeat (2) tick50();
    repeat (2) tick100();
    if (led1 !== 1'b1 || led2 !== 1'b1)
      $fatal(1, "reset leds %b %b", led1, led2);
    reset_n50 = 1;
    reset_n100 = 1;
    #1;
    if (led1 !== 1'b1 || led2 !== 1'b1)
      $fatal(1, "released leds %b %b", led1, led2);

    repeat (300) tick100();
    if (led1 !== 1'b1 || led2 !== 1'b1)
      $fatal(1, "idle leds %b %b", led1, led2);

    reset_n100 = 0;
    #1;
    reset_n100 = 1;
    #1;

    finished = 1;
    #1;
    if (led2 !== 1'b0) $fatal(1, "finished did not light led2");
    if (led1 !== 1'b1) $fatal(1, "led1 affected by finished");
    repeat (24) tick100();
    if (led2 !== 1'b0) $fatal(1, "led2 left lit phase early");
    tick100();
    if (led2 !== 1'b1) $fatal(1, "led2 did not dim");
    repeat (230) tick100();
    if (led2 !== 1'b1) $fatal(1, "led2 did not stay dim");
    tick100();
    if (led2 !== 1'b0) $fatal(1, "led2 pwm did not wrap");

    repeat (30) tick100();
    if (led2 !== 1'b1) $fatal(1, "led2 was not dim before reset");
    reset_n100 = 0;
    #1;
    if (led2 !== 1'b0) $fatal(1, "reset_n100 did not reset window");
    finished = 0;
    #1;
    if (led2 !== 1'b1) $fatal(1, "lit stayed after finished cleared");
    reset_n100 = 1;
    #1;
    if (led2 !== 1'b1) $fatal(1, "led2 after reset release");

    repeat (20) tick50();
    if (led1 !== 1'b1) $fatal(1, "led1 toggled early");

    $display("BEHAVIOR_PASS blinkers");
    $finish;
  end
endmodule
"#,
    );
}
