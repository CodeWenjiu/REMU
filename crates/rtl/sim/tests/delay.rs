use nzea::Generator;
use rtl_common::fabric::LiteBusShape;
use rtl_sim::LiteBusDelay;

#[test]
fn delayed_responses_hold_data_and_tags_together_under_backpressure() {
    let design = LiteBusDelay {
        shape: LiteBusShape::dbus(32),
        latency: 3,
    };
    nzea_test::simulate(
        &design.elaborate(),
        &design.definition_name(),
        r#"
module tb;
  reg clock = 0, reset_n = 0, valid = 0, ready = 0;
  reg [31:0] data;
  wire accept, deliver;
  wire [31:0] result;
  wire [5:0] user;
  wire id;
  LiteBusDelay_latency3 dut(
    .clock(clock), .reset_n(reset_n),
    .out_resp_valid(valid), .out_resp_ready(accept),
    .out_resp_bits_data(data), .out_resp_bits_user(data[5:0]), .out_resp_bits_id(data[0]),
    .in_bus_resp_ready(ready), .in_bus_resp_valid(deliver),
    .in_bus_resp_bits_data(result), .in_bus_resp_bits_user(user), .in_bus_resp_bits_id(id)
  );
  task tick;
    #1; clock = 1; #1; clock = 0;
  endtask
  task check_response(input [31:0] expected);
    if ({deliver, result, user, id} !== {1'b1, expected, expected[5:0], expected[0]})
      $fatal(1, "expected %h, got %b %h %h %b", expected, deliver, result, user, id);
  endtask
  initial begin
    tick(); reset_n = 1;
    valid = 1; data = 32'habcdef01; tick();
    if (deliver !== 0 || accept !== 1) $fatal(1, "wrong latency");
    data = 32'h12345602; tick();
    data = 32'h76543203;
    repeat (3) begin
      if (accept !== 0) $fatal(1, "accepted extra response while stalled");
      check_response(32'habcdef01);
      tick();
    end
    ready = 1; #1;
    if (accept !== 1) $fatal(1, "cannot refill on release");
    tick(); check_response(32'h12345602);
    valid = 0; tick(); check_response(32'h76543203);
    tick();
    if (deliver !== 0) $fatal(1, "extra response");
    valid = 1; tick(); reset_n = 0; tick();
    if (deliver !== 0) $fatal(1, "reset did not clear output");
    reset_n = 1; valid = 0; tick();
    if (deliver !== 0) $fatal(1, "reset retained an in-flight response");
    $display("BEHAVIOR_PASS delay");
    $finish;
  end
endmodule
"#,
    );
}
