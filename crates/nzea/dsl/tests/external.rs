use nzea::{
    Circuit,
    Port::{Input, Output},
    Type::UInt,
};
use nzea_test::simulate;

#[test]
fn parameterized_systemverilog_instances() {
    let ports = [Input("a", UInt(8)), Output("y", UInt(8))];
    let c = Circuit::with_ports("Bridge", &ports);
    let ext = c.ext_module(
        "AddThree",
        "Increment",
        &ports,
        &[("WIDTH", 8), ("AMOUNT", 3)],
    );
    let first = c.instance("first", &ext);
    let second = c.instance("second", &ext);
    first.signal("a").connect(c.signal("a"));
    second.signal("a").connect(first.signal("y"));
    c.signal("y").connect(second.signal("y"));
    simulate(
        &c,
        "Bridge",
        r#"
module Increment #(parameter WIDTH = 1, AMOUNT = 1) (
  input [WIDTH-1:0] a, output [WIDTH-1:0] y
);
  assign y = a + AMOUNT;
endmodule
module tb;
  reg [7:0] a;
  wire [7:0] y;
  Bridge dut(.*);
  integer i;
  initial begin
    for (i = 0; i < 256; i = i+1) begin
      a = i; #1;
      if (y !== ((i+6) & 255)) $fatal(1, "input %d got %d", i, y);
    end
    $display("BEHAVIOR_PASS external");
    $finish;
  end
endmodule
"#,
    );
}
