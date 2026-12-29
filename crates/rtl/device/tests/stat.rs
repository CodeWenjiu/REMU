use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nzea::Generator;
use rtl_common::stat::{
    self, StatBox, StatCounter, StatDerived, StatRegion, StatSchema, StatScope, with_stats,
};
use rtl_device::BenchTimer;

const WIDTH: u32 = 32;
const USER: u32 = 2;
const ID: u32 = 1;
const BASE: u64 = 0x0020_0000;
const SIZE: u64 = 0x20;

fn timer() -> BenchTimer {
    BenchTimer::new(WIDTH, USER, ID, BASE, SIZE)
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nzea-stat-{}-{}-{}",
            tag,
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn region() -> StatRegion {
    StatRegion::new("g", "group")
}

fn counter(name: &str) -> StatCounter {
    StatCounter {
        name: name.to_owned(),
        width: 8,
        source: "core".to_owned(),
        region: region(),
        doc: String::new(),
    }
}

fn derived(name: &str, expr: &str) -> StatDerived {
    StatDerived {
        name: name.to_owned(),
        expr: expr.to_owned(),
        source: "core".to_owned(),
        region: region(),
        unit: String::new(),
        digits: 4,
        doc: String::new(),
    }
}

fn schema(derived_entries: Vec<StatDerived>, counters: Vec<StatCounter>) -> StatSchema {
    StatSchema {
        regions: vec![region()],
        counters,
        derived: derived_entries,
    }
}

#[test]
fn expression_grammar_and_unavailability() {
    let eval = |expr: &str, values: &[(&str, f64)]| {
        let node = stat::expr::parse(expr).unwrap();
        stat::expr::eval(&node, &|name| {
            values
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| *value)
        })
    };
    assert_eq!(eval("1 + 2 * 3", &[]), Some(7.0));
    assert_eq!(eval("(1 + 2) * 3", &[]), Some(9.0));
    assert_eq!(eval("-x + 1", &[("x", 3.0)]), Some(-2.0));
    assert_eq!(eval("2 * -x", &[("x", 3.0)]), Some(-6.0));
    assert_eq!(eval("max(2, x)", &[("x", 3.0)]), Some(3.0));
    assert_eq!(eval("min(2, x)", &[("x", 3.0)]), Some(2.0));
    assert_eq!(eval("abs(0 - x)", &[("x", 3.0)]), Some(3.0));
    assert_eq!(eval("floor(x / 2)", &[("x", 3.0)]), Some(1.0));
    assert_eq!(eval("x / 0", &[("x", 5.0)]), None);
    assert_eq!(eval("x / y", &[("x", 5.0), ("y", 0.0)]), None);
    assert_eq!(eval("x + missing", &[("x", 5.0)]), None);
    for bad in ["1 +", "(1 + 2", "1 2", "bogus(1)", "max(1)", ""] {
        assert!(stat::expr::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn schema_validation_toml_and_evaluation() {
    let good = schema(
        vec![
            derived("ratio", "stat_a / stat_b"),
            derived("inverse", "1 / ratio"),
        ],
        vec![counter("stat_a"), counter("stat_b")],
    );
    good.validate().unwrap();
    let values = HashMap::from([("stat_a".to_owned(), 5), ("stat_b".to_owned(), 2)]);
    let evaluated = good.evaluate(&values);
    assert_eq!(evaluated["ratio"], Some(2.5));
    assert_eq!(evaluated["inverse"], Some(0.4));
    let zero = HashMap::from([("stat_a".to_owned(), 5), ("stat_b".to_owned(), 0)]);
    let unavailable = good.evaluate(&zero);
    assert_eq!(unavailable["ratio"], None);
    assert_eq!(unavailable["inverse"], None);

    let toml = good.to_toml("NzeaCore");
    assert!(toml.starts_with("schema = 2\n"));
    assert!(toml.contains("design = \"NzeaCore\""));
    assert!(toml.contains("[[region]]\nname = \"g\"\ndoc = \"group\"\n"));
    assert!(toml.contains(
        "[[counter]]\nname = \"stat_a\"\nwidth = 8\nsource = \"core\"\nregion = \"g\"\n"
    ));
    assert!(toml.contains("[[derived]]\nname = \"ratio\"\nexpr = \"stat_a / stat_b\"\nsource = \"core\"\nregion = \"g\"\n"));
    assert!(toml.contains("digits = 4\n"));

    let escaped = StatSchema {
        regions: vec![StatRegion::new("g", "a \"quoted\" doc\\x")],
        counters: vec![],
        derived: vec![],
    };
    assert!(
        escaped
            .to_toml("NzeaCore")
            .contains("doc = \"a \\\"quoted\\\" doc\\\\x\"")
    );

    assert!(
        schema(
            vec![derived("bad", "stat_missing + 1")],
            vec![counter("stat_a")]
        )
        .validate()
        .unwrap_err()
        .contains("stat_missing")
    );
    assert!(
        schema(
            vec![derived("cpi", "1 / ipc"), derived("ipc", "stat_a / stat_b")],
            vec![counter("stat_a"), counter("stat_b")]
        )
        .validate()
        .is_err()
    );
    assert!(
        schema(vec![], vec![counter("stat_a"), counter("stat_a")])
            .validate()
            .is_err()
    );
    assert!(
        schema(vec![derived("stat_a", "1")], vec![counter("stat_a")])
            .validate()
            .is_err()
    );
    assert!(
        schema(
            vec![derived("r", "1")],
            vec![StatCounter {
                name: "stat_a".to_owned(),
                width: 8,
                source: "Core".to_owned(),
                region: region(),
                doc: String::new(),
            }]
        )
        .validate()
        .is_err()
    );
    assert!(
        schema(
            vec![],
            vec![StatCounter {
                name: "cycle".to_owned(),
                width: 8,
                source: "core".to_owned(),
                region: region(),
                doc: String::new(),
            }]
        )
        .validate()
        .is_err()
    );
    assert!(
        schema(
            vec![],
            vec![StatCounter {
                name: "stat_w".to_owned(),
                width: 65,
                source: "core".to_owned(),
                region: region(),
                doc: String::new(),
            }]
        )
        .validate()
        .is_err()
    );
    let mut bad_digits = derived("r", "1");
    bad_digits.digits = 31;
    assert!(schema(vec![bad_digits], vec![]).validate().is_err());
}

#[test]
fn box_verilog_is_named_after_the_counter() {
    let counter = StatCounter {
        name: "stat_core_middle_cycle".to_owned(),
        width: 32,
        source: "middle".to_owned(),
        region: region(),
        doc: String::new(),
    };
    let text = StatBox::verilog("stat_core_middle_cycle", &counter);
    assert!(text.contains("module stat_core_middle_cycle("));
    assert!(text.contains("input clock"));
    assert!(text.contains("input reset_n"));
    assert!(text.contains("input en"));
    assert!(text.contains("input [63:0] data"));
    assert!(text.contains("output [63:0] value"));
    assert!(text.contains("reg [31:0] stat_core_middle_cycle /*verilator public_flat_rd*/;"));
    assert!(text.contains("assign value = stat_core_middle_cycle;"));
    assert!(text.contains("if (!reset_n) stat_core_middle_cycle <= '0;"));
    assert!(text.contains("else if (en) stat_core_middle_cycle <= data;"));
}

#[test]
fn scopes_and_rules_compose_names() {
    assert_eq!(StatScope::root().name(), "root");
    let scope = StatScope::root().child("core").child("middle");
    assert_eq!(scope.path, vec!["core", "middle"]);
    assert_eq!(scope.name(), "core.middle");

    let (design, table) = with_stats(|| {
        nzea::interface! {
            struct StatScopeIo() {
                clock: Input(nzea::Type::Clock),
                reset_n: Input(nzea::Type::Bool),
            }
        }
        let c = nzea::Circuit::with_ports("StatScopeSample", &StatScopeIo::ports());
        let io = StatScopeIo::bind(&c);
        let scope = StatScope::root().child("core").child("middle");
        let handle = scope.stat(
            &c,
            io.clock,
            io.reset_n,
            "cycle",
            &StatRegion::new("throughput", "Retire throughput"),
            "core clock cycles",
        );
        let one = c.uint(1, 1);
        handle.inc(one);
        scope.rule(
            "ipc",
            "stat_core_middle_inst_commit / stat_core_middle_cycle",
            &StatRegion::new("throughput", "Retire throughput"),
            "",
            4,
            "instructions per cycle",
        );
        assert!(c.verify());
        c
    });
    assert!(design.verify());
    assert_eq!(table.counters().len(), 1);
    assert_eq!(table.counters()[0].name, "stat_core_middle_cycle");
    assert_eq!(table.counters()[0].source, "middle");
    assert_eq!(table.counters()[0].width, 64);
    assert_eq!(table.derived()[0].name, "ipc");
    assert_eq!(table.derived()[0].source, "middle");
    assert!(table.schema.validate().is_err());
}

#[test]
fn default_bench_timer_has_no_stats() {
    let design = timer().elaborate();
    assert!(design.verify());
    let mlir = design.mlir();
    assert!(!mlir.contains("stat_"), "{mlir}");
    assert!(!mlir.contains("bench_timer_bucket"));
}

#[test]
fn bench_timer_declares_aggregates_and_histogram() {
    let (design, table) = with_stats(|| timer().elaborate());
    assert!(design.verify());
    assert!(!table.is_empty());
    let counters = table.counters();
    assert_eq!(counters.len(), 5 + 32);
    assert_eq!(table.derived().len(), 0);
    assert_eq!(table.regions().len(), 1);
    assert_eq!(table.regions()[0].name, "bus");
    assert_eq!(table.regions()[0].doc, "Off-chip bus residency");

    let mut expected = vec![
        "stat_bench_timer_steps".to_owned(),
        "stat_bench_timer_last".to_owned(),
        "stat_bench_timer_max".to_owned(),
        "stat_bench_timer_min".to_owned(),
        "stat_bench_timer_sum".to_owned(),
    ];
    expected.extend((0..32).map(|i| format!("stat_bench_timer_bucket_{i:02}")));
    for (counter, name) in counters.iter().zip(expected.iter()) {
        assert_eq!(&counter.name, name);
        assert_eq!(counter.width, 64);
        assert_eq!(counter.source, "bench_timer");
        assert_eq!(counter.region.name, "bus");
    }
    assert_eq!(counters[0].doc, "control steps the timer recorded");
    assert_eq!(counters[5].doc, "measured steps of 1 to 1 cycles");
    assert_eq!(
        counters[5 + 31].doc,
        "measured steps of 2147483648 cycles or more"
    );

    let mlir = design.mlir();
    assert!(mlir.contains("stat_bench_timer_steps"), "{mlir}");
    assert!(mlir.contains("stat_bench_timer_bucket_31"), "{mlir}");

    let dir = TempDir::new("emit");
    fs::write(dir.path().join("filelist.f"), "Middle.sv").unwrap();
    table.emit(dir.path(), "BenchTimer").unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("BenchTimer.stats.toml")).unwrap(),
        table.schema.to_toml("BenchTimer")
    );
    let filelist = fs::read_to_string(dir.path().join("filelist.f")).unwrap();
    let lines: Vec<_> = filelist.lines().collect();
    assert_eq!(lines[0], "Middle.sv");
    assert_eq!(lines.len(), 1 + counters.len());
    for (line, counter) in lines[1..].iter().zip(counters.iter()) {
        let file = format!("{}.sv", counter.name);
        assert_eq!(*line, file);
        assert_eq!(
            fs::read_to_string(dir.path().join(&file)).unwrap(),
            StatBox::verilog(&counter.name, counter)
        );
    }
    table.emit(dir.path(), "BenchTimer").unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("filelist.f")).unwrap(),
        filelist
    );
}

#[test]
fn bench_timer_stats_are_real_in_simulation() {
    let (design, table) = with_stats(|| timer().elaborate());
    assert!(design.verify());
    let dir = nzea_test::lower(&design, "BenchTimer");
    table.emit(dir.path(), "BenchTimer").unwrap();

    let mut tb = String::from(
        r#"`timescale 1ns/1ps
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

  function integer bucket_of;
    input [63:0] value;
    integer i;
  begin
    bucket_of = 0;
    for (i = 0; i < 32; i = i + 1)
      if (value >= (64'd1 << i)) bucket_of = i;
  end
  endfunction

  reg [31:0] steps, last1, last2, maxv, minv, sumv;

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

    repeat (2) @(posedge clock);
    if (dut.stat_bench_timer_steps.stat_bench_timer_steps !== 64'd0)
      $fatal(1, "warmup steps were counted");

    write_reg(START, 32'h0);
    repeat (8) @(posedge clock);
    write_reg(STOP, 32'h0);
    access(STEPS, 32'h0, 1'b0, steps);
    access(LAST, 32'h0, 1'b0, last1);
    if (steps !== 32'd1 || last1 === 32'h0)
      $fatal(1, "first interval wrong: steps=%0d last=%0d", steps, last1);

    write_reg(START, 32'h0);
    repeat (24) @(posedge clock);
    write_reg(STOP, 32'h0);
    access(STEPS, 32'h0, 1'b0, steps);
    access(LAST, 32'h0, 1'b0, last2);
    access(MAX, 32'h0, 1'b0, maxv);
    access(MIN, 32'h0, 1'b0, minv);
    access(SUM, 32'h0, 1'b0, sumv);
    if (steps !== 32'd2 || last2 <= last1)
      $fatal(1, "second interval wrong: steps=%0d last1=%0d last2=%0d", steps, last1, last2);
    if (maxv !== last2 || minv !== last1 || sumv !== last1 + last2)
      $fatal(1, "aggregates wrong: last=%0d/%0d max=%0d min=%0d sum=%0d", last1, last2, maxv, minv, sumv);

    repeat (2) @(posedge clock);
    if (dut.stat_bench_timer_steps.stat_bench_timer_steps !== {32'd0, steps})
      $fatal(1, "steps stat mismatch");
    if (dut.stat_bench_timer_last.stat_bench_timer_last !== {32'd0, last2})
      $fatal(1, "last stat mismatch");
    if (dut.stat_bench_timer_max.stat_bench_timer_max !== {32'd0, maxv})
      $fatal(1, "max stat mismatch");
    if (dut.stat_bench_timer_min.stat_bench_timer_min !== {32'd0, minv})
      $fatal(1, "min stat mismatch");
    if (dut.stat_bench_timer_sum.stat_bench_timer_sum !== {32'd0, sumv})
      $fatal(1, "sum stat mismatch");
"#,
    );
    for index in 0..32 {
        let path =
            format!("dut.stat_bench_timer_bucket_{index:02}.stat_bench_timer_bucket_{index:02}");
        let expected = format!(
            "((bucket_of({{32'd0, last1}}) == {index}) ? 64'd1 : 64'd0) + ((bucket_of({{32'd0, last2}}) == {index}) ? 64'd1 : 64'd0)"
        );
        tb.push_str(&format!(
            "    if ({path} !== {expected})\n      $fatal(1, \"bucket {index:02} mismatch: %0d\", {path});\n"
        ));
    }
    tb.push_str(
        r#"    $display("BEHAVIOR_PASS bench_timer_stats");
    $finish;
  end
endmodule
"#,
    );
    fs::write(dir.path().join("tb.sv"), tb).unwrap();
    let mut files = vec!["design.sv".to_owned()];
    files.extend(table.counters().iter().map(|c| format!("{}.sv", c.name)));
    files.push("tb.sv".to_owned());
    let mut args = vec!["-g2012", "-s", "tb", "-o", "sim.vvp", "design.sv"];
    for file in &files[1..files.len() - 1] {
        args.push(file);
    }
    args.push("tb.sv");
    nzea_test::run("iverilog", &args, dir.path());
    let out = nzea_test::run("vvp", &["sim.vvp"], dir.path());
    assert!(out.contains("BEHAVIOR_PASS"), "{out}");
}
