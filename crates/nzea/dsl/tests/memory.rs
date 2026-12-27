use nzea::{
    Circuit, Field,
    Port::{Input, Output},
    Type::{AsyncReset, Bool, Bundle, Clock, UInt},
};
use nzea_test::simulate;

#[test]
fn independent_domains_and_nested_full_word_write() {
    let c = Circuit::with_ports(
        "Domains",
        &[
            Input("clk_a", Clock),
            Input("clk_b", Clock),
            Input("rst_a", Bool),
            Input("rst_b", AsyncReset),
            Input("write", Bool),
            Input("value", UInt(17)),
            Output("stored", UInt(17)),
            Output("qa", Bool),
            Output("qb", Bool),
        ],
    );
    let a = c.domain(c.signal("clk_a"), c.signal("rst_a"));
    let b = c.domain(c.signal("clk_b"), c.signal("rst_b"));
    for (domain, name) in [(a, "qa"), (b, "qb")] {
        let state = domain.reg_init(&format!("{name}Reg"), c.uint(0, 1));
        state.connect(!state);
        c.signal(name).connect(state);
    }
    let row = Bundle(vec![
        Field::aligned("tag", Bool),
        Field::aligned("lanes", UInt(8).vector(2)),
    ]);
    let ram = a.sync_read_mem("storage", 2, row.clone());
    let data = c.wire("data", row);
    let value = c.signal("value");
    data.field("tag").connect(value.bit(16));
    data.field("lanes").index(0).connect(value.bits(7, 0));
    data.field("lanes").index(1).connect(value.bits(15, 8));
    let addr = c.uint(1, 1);
    ram.writer.write(addr, data, c.signal("write"));
    let result = ram.reader.read(addr, !c.signal("write"));
    let lanes = result.field("lanes");
    c.signal("stored")
        .connect(result.field("tag").cat(lanes.index(1)).cat(lanes.index(0)));
    simulate(
        &c,
        "Domains",
        r#"
module tb;
  reg clk_a = 0, clk_b = 0, rst_a = 1, rst_b = 0, write = 1;
  reg [16:0] value = 17'h1ca75;
  wire [16:0] stored;
  wire qa, qb;
  Domains dut(.*);
  initial begin
    #1 rst_b = 1; clk_a = 1; #1 clk_a = 0;
    if ({qa,qb} !== 2'b00) $fatal(1, "initial resets");
    rst_b = 0; rst_a = 0; write = 0; value = 0;
    #1 clk_b = 1; #1 clk_b = 0;
    if ({qa,qb} !== 2'b01) $fatal(1, "clock B");
    #1 clk_a = 1; #1 clk_a = 0;
    if ({qa,qb} !== 2'b11 || stored !== 17'h1ca75) $fatal(1, "clock A or payload");
    rst_a = 1; rst_b = 1; #1;
    if ({qa,qb} !== 2'b10) $fatal(1, "async reset");
    clk_a = 1; #1;
    if ({qa,qb} !== 2'b00 || stored !== 17'h1ca75) $fatal(1, "sync reset or RAM retention");
    $display("BEHAVIOR_PASS domains");
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn masked_sync_and_combinational_read() {
    let c = Circuit::with_ports(
        "Memory",
        &[
            Input("clk", Clock),
            Input("rst", Bool),
            Input("raddr", UInt(3)),
            Input("waddr", UInt(3)),
            Input("ren", Bool),
            Input("wen", Bool),
            Input("din", UInt(16)),
            Input("mask", UInt(2)),
            Output("delayed", UInt(16)),
            Output("immediate", UInt(16)),
        ],
    );
    let domain = c.domain(c.signal("clk"), c.signal("rst"));
    let sync = domain.sync_read_mem("bytes", 5, UInt(8).vector(2));
    let comb = domain.mem("words", 5, UInt(16));
    let data = c.wire("lanes", UInt(8).vector(2));
    let mask = c.wire("enables", Bool.vector(2));
    for i in 0..2 {
        data.index(i)
            .connect(c.signal("din").bits(i * 8 + 7, i * 8));
        mask.index(i).connect(c.signal("mask").bit(i));
    }
    let addr = c.signal("raddr");
    let waddr = c.signal("waddr");
    let wen = c.signal("wen");
    let read = sync.reader.read(addr, c.signal("ren"));
    sync.writer.write_masked(waddr, data, wen, mask);
    comb.writer.write(waddr, c.signal("din"), wen);
    c.signal("delayed")
        .connect(read.index(1).cat(read.index(0)));
    c.signal("immediate")
        .connect(comb.reader.read(addr, c.uint(1, 1)));
    assert_eq!(c.mlir().matches("firrtl.mem ").count(), 2);
    simulate(
        &c,
        "Memory",
        r#"
module tb;
  reg clk = 0, rst = 0, ren = 0, wen = 1;
  reg [2:0] raddr = 0, waddr = 4;
  reg [15:0] din = 16'h1234;
  reg [1:0] mask = 3;
  wire [15:0] delayed, immediate;
  Memory dut(.*);
  task tick;
    begin #2 clk = 1; #1 clk = 0; #1; end
  endtask
  initial begin
    tick();
    raddr = 4; ren = 1; waddr = 0; din = 16'h5678;
    #1; if (immediate !== 16'h1234) $fatal(1, "asynchronous read");
    tick();
    raddr = 0; waddr = 4; din = 16'habcd; mask = 1;
    #1; if (immediate !== 16'h5678 || delayed !== 16'h1234) $fatal(1, "read latency");
    tick();
    if (delayed !== 16'h5678) $fatal(1, "independent addresses");
    raddr = 4; wen = 0; tick();
    if (delayed !== 16'h12cd) $fatal(1, "low byte mask");
    ren = 0; wen = 1; din = 16'hef01; mask = 2; tick();
    din = 0; mask = 0; tick();
    wen = 0; ren = 1; mask = 3; tick(); tick();
    if (delayed !== 16'hefcd) $fatal(1, "high byte, zero mask or write enable");
    $display("BEHAVIOR_PASS memory");
    $finish;
  end
endmodule
"#,
    );
}
