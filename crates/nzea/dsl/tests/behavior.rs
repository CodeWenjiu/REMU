use nzea::{
    Circuit,
    Port::{Input, Output},
    Type::{Bool, Clock, SInt, UInt},
};
use nzea::{
    Decoupled, Field, Type, decoupled, interface, mux_1h, mux_case, mux_lookup, mux_tree, skid,
};
use nzea_test::{self as common, simulate};

#[test]
fn attributed_nodes_survive_lowering_and_synthesis() {
    let c = Circuit::with_ports("Probes", &[Input("x", UInt(8)), Output("y", UInt(8))]);
    let x = c.signal("x");
    let sum = (x + c.uint(1, 1)).node("incremented");
    c.signal("y").connect(sum.bits(7, 0));
    (!x).dont_touch("inverted");
    x.xor_reduce().node_with_attributes(
        "parity",
        &[("keep", None), ("mark_debug", Some("\"true\""))],
    );
    let dir = common::lower(&c, "Probes");
    let sv = std::fs::read_to_string(dir.path().join("design.sv")).unwrap();
    assert!(sv.contains("mark_debug = \"true\""), "{sv}");
    let script = "read_verilog -sv design.sv; synth -top Probes; check -assert;
                  select -assert-count 2 w:inverted w:parity %u a:keep %i";
    common::run("yosys", &["-p", script], dir.path());
}

#[test]
fn masked_decode_rejects_ambiguous_tables_before_emission() {
    use nzea::{BitPat, decode};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let c = Circuit::with_ports("Masked", &[Input("key", UInt(3)), Output("y", UInt(2))]);
    let key = c.signal("key");
    let before = c.mlir();
    let p = BitPat::new("b1_?0");
    for rows in [
        vec![(p, 0), (BitPat::new("b?10"), 1)],
        vec![(p, 0), (BitPat::new("b??"), 1)],
        vec![(p, 4)],
    ] {
        assert!(catch_unwind(AssertUnwindSafe(|| decode(&c, key, 2, 3, &rows))).is_err());
    }
    assert_eq!(before, c.mlir());
    c.signal("y")
        .connect(decode(&c, key, 2, 3, &[(p, 0), (BitPat::new("b0??"), 1)]));
    simulate(
        &c,
        "Masked",
        r#"
module tb;
  reg [2:0] key;
  wire [1:0] y;
  Masked dut(.*);
  integer i;
  initial begin
    for (i = 0; i < 8; i = i + 1) begin
      key = i; #1;
      if (y !== (!key[2] ? 1 : key[0] ? 3 : 0)) $fatal(1, "key=%d y=%d", key, y);
    end
    $display("BEHAVIOR_PASS masked");
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn prefix_arithmetic_preserves_carry_and_borrow() {
    for width in [1, 3, 5, 8, 66, 128] {
        let c = Circuit::with_ports(
            "Prefix",
            &[
                Input("a", UInt(width)),
                Input("b", UInt(width)),
                Input("cin", Bool),
                Output("sum", UInt(width + 1)),
                Output("diff", UInt(width + 1)),
                Output("lt", Bool),
            ],
        );
        let a = c.signal("a");
        let b = c.signal("b");
        let (sum, carry) = nzea::prefix_add(&c, "add", a, b, c.signal("cin"));
        let (diff, borrow) = nzea::prefix_sub(&c, "sub", a, b);
        c.signal("sum").connect(carry.cat(sum));
        c.signal("diff").connect(borrow.cat(diff));
        c.signal("lt").connect(nzea::prefix_lt(&c, "compare", a, b));
        simulate(
            &c,
            "Prefix",
            &r#"
module tb;
  localparam W = WIDTH;
  reg [W-1:0] a, b;
  reg cin;
  wire [W:0] sum, diff;
  wire lt;
  Prefix dut(.*);
  task check;
    begin
      #1;
      if (sum !== {1'b0, a} + b + cin || diff !== {1'b0, a} - b || lt !== (a < b))
        $fatal(1, "width=%0d a=%h b=%h cin=%b sum=%h diff=%h lt=%b", W, a, b, cin, sum, diff, lt);
    end
  endtask
  initial begin
    if (W <= 8) begin
      for (integer i = 0; i < (1 << (2*W+1)); i++) begin
        {a,b,cin} = i; check();
      end
    end else begin
      a = '1; b = 0; cin = 1; check();
      a = 0; b = 1; cin = 0; check();
      a = '1; b = '1; cin = 1; check();
      for (integer i = 0; i < W; i++) begin
        a = '1 >> i; b = 1; cin = 0; check();
        b = a; a = 1; cin = 1; check();
      end
    end
    $display("BEHAVIOR_PASS prefix");
    $finish;
  end
endmodule
"#
            .replace("WIDTH", &width.to_string()),
        );
    }
}

#[test]
fn sum_matches_includes_carry_from_discarded_bits() {
    let c = Circuit::with_ports(
        "Matches",
        &[
            Input("a", UInt(4)),
            Input("b", UInt(4)),
            Input("expected", UInt(4)),
            Output("hits", UInt(4)),
        ],
    );
    let hits = (0..4)
        .rev()
        .map(|low| {
            nzea::sum_matches(
                &format!("check{low}"),
                c.signal("a"),
                c.signal("b"),
                c.signal("expected"),
                low,
            )
        })
        .reduce(|hi, lo| hi.cat(lo))
        .unwrap();
    c.signal("hits").connect(hits);
    simulate(
        &c,
        "Matches",
        r#"
module tb;
  reg [3:0] a, b, expected, sum;
  wire [3:0] hits;
  Matches dut(.*);
  integer i, low;
  initial begin
    for (i = 0; i < 4096; i = i + 1) begin
      {a, b, expected} = i;
      sum = a + b;
      #1;
      for (low = 0; low < 4; low = low + 1)
        if (hits[low] !== ((sum >> low) == (expected >> low)))
          $fatal(1, "a=%h b=%h expected=%h low=%d", a, b, expected, low);
    end
    $display("BEHAVIOR_PASS sum_matches");
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn counter_sync_reset_load_priority_hold_and_overflow() {
    let c = Circuit::with_ports(
        "Counter8",
        &[
            Input("clk", Clock),
            Input("rst", Bool),
            Input("load", Bool),
            Input("enable", Bool),
            Input("data", UInt(8)),
            Output("y", UInt(8)),
        ],
    );
    let clk = c.signal("clk");
    let rst = c.signal("rst");
    let load = c.signal("load");
    let enable = c.signal("enable");
    let data = c.signal("data");
    let count = c.reg_init("count", clk, rst, c.uint(0, 8));
    c.when(load, || count.connect(data))
        .elsewhen(enable, || count.connect((count + c.uint(1, 1)).bits(7, 0)));
    c.signal("y").connect(count);
    simulate(&c, "Counter8", COUNTER_TB);
}

#[test]
fn combinational_signed_unsigned_exhaustive() {
    let c = Circuit::with_ports(
        "Comb",
        &[
            Input("a", UInt(3)),
            Input("b", UInt(3)),
            Input("s", SInt(3)),
            Input("t", SInt(3)),
            Input("sel", Bool),
            Output("add_u", UInt(4)),
            Output("sub_u", UInt(3)),
            Output("mul_u", UInt(6)),
            Output("and_u", UInt(3)),
            Output("or_u", UInt(3)),
            Output("xor_u", UInt(3)),
            Output("not_u", UInt(3)),
            Output("shl_u", UInt(3)),
            Output("shr_u", UInt(2)),
            Output("dshl_u", UInt(10)),
            Output("dshl_s", SInt(10)),
            Output("fixed_u", UInt(3)),
            Output("dshr_u", UInt(3)),
            Output("dshr_s", SInt(3)),
            Output("cat_u", UInt(6)),
            Output("slice_u", UInt(2)),
            Output("mux_u", UInt(3)),
            Output("lt_u", Bool),
            Output("lt_s", Bool),
            Output("eq_u", Bool),
            Output("not_sel", Bool),
            Output("sadd", SInt(4)),
            Output("smul", SInt(6)),
            Output("s_as_u", UInt(3)),
        ],
    );
    let a = c.signal("a");
    let b = c.signal("b");
    let s = c.signal("s");
    let t = c.signal("t");
    let sel = c.signal("sel");
    c.signal("add_u").connect(a + b);
    c.signal("sub_u").connect((a - b).bits(2, 0));
    c.signal("mul_u").connect(a * b);
    c.signal("and_u").connect(a & b);
    c.signal("or_u").connect(a | b);
    c.signal("xor_u").connect(a ^ b);
    c.signal("not_u").connect(!a);
    c.signal("shl_u").connect((a << 1u32).bits(2, 0));
    c.signal("shr_u").connect(a >> 1u32);
    c.signal("dshl_u").connect(a << b);
    c.signal("dshl_s").connect(s << b);
    c.signal("fixed_u").connect(a.shl_fixed(b));
    c.signal("dshr_u").connect(a >> b);
    c.signal("dshr_s").connect(s >> b);
    c.signal("cat_u").connect(a.cat(b));
    c.signal("slice_u").connect(a.bits(2, 1));
    c.signal("mux_u").connect(sel.mux(a, b));
    c.signal("lt_u").connect(a.lt(b));
    c.signal("lt_s").connect(s.lt(t));
    c.signal("eq_u").connect(a.eq(b));
    c.signal("not_sel").connect(!sel);
    c.signal("sadd").connect(s + t);
    c.signal("smul").connect(s * t);
    c.signal("s_as_u").connect(s.as_uint());
    simulate(&c, "Comb", COMB_TB);
}

const COUNTER_TB: &str = r#"`timescale 1ns/1ps
module tb;
  reg clk, rst, load, enable;
  reg [7:0] data;
  wire [7:0] y;
  Counter8 dut(.*);
  initial clk = 0;
  always #5 clk = ~clk;
  task check(input [7:0] expected, input [8*32-1:0] label);
    if (y !== expected) begin
      $display("FAIL %0s: got %0d expected %0d", label, y, expected);
      $fatal(1);
    end
  endtask
  task tick(input rst_i, input load_i, input enable_i, input [7:0] data_i);
    begin
      @(negedge clk);
      rst = rst_i; load = load_i; enable = enable_i; data = data_i;
      @(posedge clk); #1;
    end
  endtask
  initial begin
    rst = 0; load = 0; enable = 0; data = 0;
    tick(1, 0, 0, 8'h00); check(8'h00, "reset");
    tick(0, 0, 0, 8'h55); check(8'h00, "hold");
    tick(0, 0, 1, 8'h55); check(8'h01, "enable increments");
    tick(0, 0, 0, 8'h55); check(8'h01, "hold after increment");
    tick(0, 1, 1, 8'h42); check(8'h42, "load beats enable");
    tick(0, 0, 1, 8'h00); check(8'h43, "enable after load");
    tick(0, 1, 0, 8'hff); check(8'hff, "load without enable");
    tick(0, 0, 1, 8'h00); check(8'h00, "overflow wraps");
    tick(0, 1, 1, 8'h7e); check(8'h7e, "load priority again");
    @(negedge clk); rst = 1; load = 1; enable = 1; data = 8'h11; #1;
    check(8'h7e, "reset is synchronous");
    @(posedge clk); #1; check(8'h00, "reset on edge");
    tick(0, 0, 0, 8'h00); check(8'h00, "hold after reset");
    $display("BEHAVIOR_PASS counter");
    $finish;
  end
endmodule
"#;

const COMB_TB: &str = r#"`timescale 1ns/1ps
module tb;
  reg [2:0] a, b, s, t;
  reg sel;
  wire [3:0] add_u, sadd;
  wire [5:0] mul_u, cat_u, smul;
  wire [2:0] sub_u, and_u, or_u, xor_u, not_u, shl_u, mux_u, s_as_u;
  wire [1:0] shr_u, slice_u;
  wire [9:0] dshl_u, dshl_s;
  wire [2:0] fixed_u, dshr_u, dshr_s;
  wire lt_u, lt_s, eq_u, not_sel;
  Comb dut(.*);
  integer ia, ib, is, it, isel, sv, tv;
  task check(input [31:0] got, input [31:0] expected, input [8*32-1:0] label);
    if (got !== expected) begin
      $display("FAIL a=%0d b=%0d s=%0d t=%0d sel=%0d %0s: got %0d expected %0d",
               ia, ib, is, it, isel, label, got, expected);
      $fatal(1);
    end
  endtask
  initial begin
    for (isel = 0; isel < 2; isel = isel + 1)
      for (ia = 0; ia < 8; ia = ia + 1)
        for (ib = 0; ib < 8; ib = ib + 1)
          for (is = 0; is < 8; is = is + 1)
            for (it = 0; it < 8; it = it + 1) begin
              a = ia[2:0]; b = ib[2:0]; s = is[2:0]; t = it[2:0]; sel = isel[0];
              #1;
              sv = (is >= 4) ? is - 8 : is; tv = (it >= 4) ? it - 8 : it;
              check(add_u, ia + ib, "add_u"); check(sub_u, (ia - ib) & 7, "sub_u");
              check(mul_u, ia * ib, "mul_u"); check(and_u, ia & ib, "and_u");
              check(or_u, ia | ib, "or_u"); check(xor_u, ia ^ ib, "xor_u");
              check(not_u, (~ia) & 7, "not_u"); check(shl_u, (ia << 1) & 7, "shl_u");
              check(shr_u, ia >> 1, "shr_u"); check(cat_u, (ia << 3) | ib, "cat_u");
              check(slice_u, (ia >> 1) & 3, "slice_u"); check(mux_u, isel ? ia : ib, "mux_u");
              check(lt_u, (ia < ib) ? 1 : 0, "lt_u"); check(lt_s, (sv < tv) ? 1 : 0, "lt_s");
              check(eq_u, (ia == ib) ? 1 : 0, "eq_u"); check(not_sel, isel ? 0 : 1, "not_sel");
              check(s_as_u, is & 7, "s_as_u"); check(sadd, (sv + tv) & 15, "sadd");
              check(smul, (sv * tv) & 63, "smul");
              check(dshl_u, ia << ib, "dshl_u"); check(dshl_s, (sv << ib) & 1023, "dshl_s");
              check(fixed_u, (ia << ib) & 7, "fixed_u");
              check(dshr_u, ia >> ib, "dshr_u"); check(dshr_s, (sv >>> ib) & 7, "dshr_s");
            end
    $display("BEHAVIOR_PASS combinational");
    $finish;
  end
endmodule
"#;

#[test]
fn two_stage_elastic_slice_behavior() {
    let bus = decoupled(UInt(8));
    let c = Circuit::with_ports(
        "Top",
        &[
            Input("clk", Clock),
            Input("rst", Bool),
            Input("in_valid", Bool),
            Output("in_ready", Bool),
            Input("in_bits", UInt(8)),
            Output("out_valid", Bool),
            Input("out_ready", Bool),
            Output("out_bits", UInt(8)),
        ],
    );
    let def = c.define(
        "Slice",
        &[
            Input("clk", Clock),
            Input("rst", Bool),
            Input("src", bus.clone()),
            Output("dst", bus.clone()),
        ],
        |m| {
            let clk = m.signal("clk");
            let rst = m.signal("rst");
            let src = m.signal("src");
            let dst = m.signal("dst");
            let sv = src.field("valid");
            let sr = src.field("ready");
            let sb = src.field("bits");
            let dv = dst.field("valid");
            let dr = dst.field("ready");
            let db = dst.field("bits");
            let valid = m.reg_init("valid", clk, rst, m.uint(0, 1));
            let bits = m.reg("bits", UInt(8), clk);
            let ready = !valid | dr;
            sr.connect(ready);
            dv.connect(valid);
            db.connect(bits);
            m.when(sv & ready, || {
                bits.connect(sb);
                valid.connect(m.uint(1, 1));
            })
            .elsewhen(dr, || valid.connect(m.uint(0, 1)));
        },
    );
    let first = c.instance("first", &def);
    let second = c.instance("second", &def);
    let clk = c.signal("clk");
    let rst = c.signal("rst");
    first.signal("clk").connect(clk);
    first.signal("rst").connect(rst);
    second.signal("clk").connect(clk);
    second.signal("rst").connect(rst);
    first
        .signal("src")
        .field("valid")
        .connect(c.signal("in_valid"));
    first
        .signal("src")
        .field("bits")
        .connect(c.signal("in_bits"));
    c.signal("in_ready")
        .connect(first.signal("src").field("ready"));
    second.signal("src").connect(first.signal("dst"));
    c.signal("out_valid")
        .connect(second.signal("dst").field("valid"));
    c.signal("out_bits")
        .connect(second.signal("dst").field("bits"));
    second
        .signal("dst")
        .field("ready")
        .connect(c.signal("out_ready"));
    simulate(&c, "Top", ELASTIC_TB);
}

#[test]
fn vector_access_nested_when_and_async_reset() {
    let c = Circuit::with_ports(
        "Select",
        &[
            Input("clk", Clock),
            Input("rst", Type::AsyncReset),
            Input("sel", Bool),
            Input("enable", Bool),
            Input("a", UInt(8)),
            Input("b", UInt(8)),
            Output("y", UInt(8)),
        ],
    );
    let data = c.wire("data", UInt(8).vector(2));
    data.index(0).connect(c.signal("a"));
    data.index(1).connect(c.signal("b"));
    let result = c.reg_init("result", c.signal("clk"), c.signal("rst"), c.uint(0, 8));
    let selected = data.at(c.signal("sel"));
    c.when(c.signal("enable"), || {
        c.when(selected.bit(7), || result.connect(!selected))
            .otherwise(|| result.connect(selected));
    })
    .otherwise(|| result.connect(c.uint(42, 8)));
    c.signal("y").connect(result);
    simulate(
        &c,
        "Select",
        r#"
module tb;
  reg clk = 0, rst = 0, enable = 1, sel = 0;
  reg [7:0] a = 8'h12, b = 8'hf0;
  wire [7:0] y;
  Select dut(.*);
  task tick(input [7:0] expected);
    begin
      #2 clk = 1; #1;
      if (y !== expected) $fatal(1, "got %h expected %h", y, expected);
      clk = 0;
    end
  endtask
  initial begin
    tick(8'h12);
    sel = 1; tick(8'h0f);
    enable = 0; tick(8'd42);
    #1 rst = 1; #1;
    if (y !== 0) $fatal(1, "async reset failed");
    $display("BEHAVIOR_PASS select");
    $finish;
  end
endmodule
"#,
    );
}

interface! {
    pub struct QueueIo(width: u32) {
        clk: Input(Clock), rst: Input(Bool), flush: Input(Bool),
        src: Input(decoupled(payload(width))),
        dst: Output(decoupled(payload(width))),
    }
}

fn payload(width: u32) -> Type {
    Type::Bundle(vec![
        Field::aligned("data", UInt(width)),
        Field::aligned("id", UInt(3)),
    ])
}

#[test]
fn skid_buffer_matches_queue_with_flush() {
    let ports = QueueIo::ports(8);
    let c = Circuit::with_ports("Buffered", &ports);
    let io = QueueIo::bind(&c);
    let buffer = c.define("Skid", &ports, |m| {
        let io = QueueIo::bind(m);
        skid(
            m,
            "req",
            io.clk,
            io.rst,
            io.flush,
            Decoupled::bind(io.src),
            Decoupled::bind(io.dst),
        );
    });
    let q = QueueIo::instance(&c.instance("buffer", &buffer));
    q.clk.connect(io.clk);
    q.rst.connect(io.rst);
    q.flush.connect(io.flush);
    q.src.connect(io.src);
    io.dst.connect(q.dst);
    simulate(
        &c,
        "Buffered",
        r#"
module tb;
  reg clk = 0, rst = 1, flush, src_valid, dst_ready;
  reg [7:0] src_bits_data;
  reg [2:0] src_bits_id;
  wire src_ready, dst_valid;
  wire [7:0] dst_bits_data;
  wire [2:0] dst_bits_id;
  Buffered dut(.*);
  reg [10:0] queue [0:1];
  integer n = 0, i, seed = 17;
  initial begin
    #1 clk = 1; #1 clk = 0; rst = 0;
    for (i = 0; i < 1024; i = i + 1) begin
      {src_valid, dst_ready, src_bits_id, src_bits_data} = $random(seed);
      flush = (i % 17 == 0);
      #1;
      if (src_ready !== (n < 2) || dst_valid !== (n != 0)) $fatal(1, "handshake at %d", i);
      if (n != 0 && {dst_bits_id, dst_bits_data} !== queue[0]) $fatal(1, "payload at %d", i);
      if (dst_valid && dst_ready) begin queue[0] = queue[1]; n = n - 1; end
      if (src_valid && src_ready) begin queue[n] = {src_bits_id, src_bits_data}; n = n + 1; end
      if (flush) n = 0;
      clk = 1; #1 clk = 0;
    end
    $display("BEHAVIOR_PASS skid");
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn selectors_match_priority_and_one_hot_contracts() {
    let c = Circuit::with_ports(
        "Selectors",
        &[
            Input("sel", UInt(3)),
            Output("priority_y", UInt(4)),
            Output("lookup_y", UInt(4)),
            Output("onehot_y", UInt(4)),
            Output("tree_y", UInt(4)),
        ],
    );
    let sel = c.signal("sel");
    let [a, b, d, z] = [1, 2, 4, 8].map(|v| c.uint(v, 4));
    c.signal("priority_y")
        .connect(mux_case(z, &[(sel.bit(0), a), (sel.bit(1), b)]));
    c.signal("lookup_y")
        .connect(mux_lookup(sel, z, &[(c.uint(2, 3), a), (c.uint(6, 3), b)]));
    c.signal("onehot_y").connect(mux_1h(&c, sel, &[a, b, d]));
    c.signal("tree_y")
        .connect(mux_tree(sel.bits(1, 0), &[a, b, d, z]));
    simulate(
        &c,
        "Selectors",
        r#"
module tb;
  reg [2:0] sel;
  wire [3:0] priority_y, lookup_y, onehot_y, tree_y;
  Selectors dut(.*);
  integer i;
  initial begin
    for (i = 0; i < 8; i = i + 1) begin
      sel = i; #1;
      if (priority_y !== (sel[0] ? 1 : sel[1] ? 2 : 8)) $fatal(1, "priority");
      if (lookup_y !== (i == 2 ? 1 : i == 6 ? 2 : 8)) $fatal(1, "lookup");
      if (onehot_y !== i || tree_y !== (1 << (i % 4))) $fatal(1, "selection");
    end
    $display("BEHAVIOR_PASS selectors");
    $finish;
  end
endmodule
"#,
    );
}

const ELASTIC_TB: &str = r#"`timescale 1ns/1ps
module tb;
  reg clk, rst, in_valid, out_ready;
  reg [7:0] in_bits;
  wire in_ready, out_valid;
  wire [7:0] out_bits;
  Top dut(.*);
  always #5 clk = ~clk;
  task check(input [31:0] got, input [31:0] expected, input [8*32-1:0] label);
    if (got !== expected) begin
      $display("FAIL %0s: got %0d expected %0d", label, got, expected);
      $fatal(1);
    end
  endtask
  task tick(input rst_i, input in_valid_i, input [7:0] in_bits_i, input out_ready_i);
    begin
      @(negedge clk);
      rst = rst_i; in_valid = in_valid_i; in_bits = in_bits_i; out_ready = out_ready_i;
      @(posedge clk); #1;
    end
  endtask
  initial begin
    clk = 0; rst = 1; in_valid = 0; in_bits = 0; out_ready = 0;
    tick(1, 0, 8'h00, 0);
    check(in_ready, 1, "reset ready"); check(out_valid, 0, "reset valid clear");
    tick(0, 1, 8'h11, 0);
    check(out_valid, 0, "two stage latency"); check(in_ready, 1, "stage1 accepts");
    tick(0, 0, 8'h00, 0);
    check(out_valid, 1, "stage2 receives"); check(out_bits, 8'h11, "stage2 payload");
    check(in_ready, 1, "stage1 empty");
    tick(1, 0, 8'h00, 0);
    check(out_valid, 0, "reset clears valid"); check(in_ready, 1, "reset clears stage1");
    tick(0, 1, 8'h11, 0);
    check(out_valid, 0, "refill stage1");
    tick(0, 1, 8'h22, 0);
    check(out_valid, 1, "full out valid"); check(out_bits, 8'h11, "full out payload");
    check(in_ready, 0, "full backpressure");
    tick(0, 1, 8'h99, 0);
    check(out_valid, 1, "blocked valid"); check(out_bits, 8'h11, "blocked payload");
    check(in_ready, 0, "blocked ready");
    tick(0, 1, 8'haa, 0);
    check(out_valid, 1, "blocked valid holds"); check(out_bits, 8'h11, "blocked payload holds");
    check(in_ready, 0, "blocked ready holds");
    tick(0, 1, 8'h33, 1);
    check(out_valid, 1, "release valid"); check(out_bits, 8'h22, "release advances");
    check(in_ready, 1, "release ready");
    tick(0, 1, 8'h44, 1);
    check(out_valid, 1, "throughput valid 33"); check(out_bits, 8'h33, "throughput payload 33");
    check(in_ready, 1, "throughput ready 33");
    tick(0, 1, 8'h55, 1);
    check(out_valid, 1, "throughput valid 44"); check(out_bits, 8'h44, "throughput payload 44");
    check(in_ready, 1, "throughput ready 44");
    tick(0, 0, 8'h00, 1);
    check(out_valid, 1, "drain valid 55"); check(out_bits, 8'h55, "drain payload 55");
    check(in_ready, 1, "drain ready");
    tick(0, 0, 8'h00, 1);
    check(out_valid, 0, "drained empty"); check(in_ready, 1, "drained ready");
    tick(0, 0, 8'h00, 0);
    check(out_valid, 0, "empty stays clear"); check(in_ready, 1, "empty ready without dst");
    $display("BEHAVIOR_PASS elastic");
    $finish;
  end
endmodule
"#;
