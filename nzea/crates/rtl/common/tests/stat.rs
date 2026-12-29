use nzea::{
    Circuit, Interface,
    Type::{Bool, Clock, UInt},
    interface,
};
use nzea_test::{lower, run};
use rtl_common::stat::{StatRegion, channel, rule, sample, stats, with_stats};

interface! {
    struct ReceiverIo() {
        #[clock]
        clock: Input(Clock),
        #[reset(active_high)]
        reset: Input(Bool),
        req: Input(Decoupled(UInt(8))),
        accept: Input(Bool),
    }
}

#[test]
fn disabled_stats_skip_guards_and_signals_without_a_domain() {
    let c = Circuit::with_ports("NoStats", &[]);
    let before = c.mlir();
    let mut calls = 0;
    stats! {
        top.flow {
            event => { calls += 1; c.uint(1, 1) },
            #[when({ calls += 1; true })]
            guarded => c.uint(0, 1),
        }
    }
    assert_eq!(calls, 0);
    assert_eq!(before, c.mlir());
}

#[test]
fn channel_partitions_cycles_and_resets_with_the_active_domain() {
    let c = Circuit::with_ports("Receiver", &ReceiverIo::ports());
    let io = ReceiverIo::bind(&c);
    let _domain = c.enter_domain(io.domain().unwrap());
    io.req.ready.connect(io.accept);
    let mut calls = 0;
    let ((), table) = with_stats(|| {
        stats! {
            top.rx.flow("Receiver activity") {
                req("accepted requests") => channel({ calls += 1; io.req }),
                #[when(false)]
                skipped => { calls += 1; io.req.valid },
                cycles => c.uint(1, 1),
                payload => sample(io.req.bits),
                utilization("accepted requests per cycle") =>
                    rule("stat_top_rx_req / stat_top_rx_cycles", "", 3),
            }
        }
    });
    assert_eq!(calls, 1);
    table.schema().validate().unwrap();
    assert_eq!(
        table.regions(),
        [StatRegion::new("flow", "Receiver activity")]
    );
    assert_eq!(table.counters()[0].doc, "accepted requests");
    assert!(table.counters().iter().all(|c| c.source == "rx"));
    assert_eq!(
        table
            .counters()
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        [
            "stat_top_rx_req",
            "stat_top_rx_req_stall",
            "stat_top_rx_req_idle",
            "stat_top_rx_cycles",
            "stat_top_rx_payload"
        ]
    );
    assert_eq!(table.derived()[0].name, "utilization");
    assert_eq!(table.derived()[0].digits, 3);

    let dir = lower(&c, "Receiver");
    table.emit(dir.path(), "Receiver").unwrap();
    std::fs::write(dir.path().join("tb.sv"), RECEIVER_TB).unwrap();
    run(
        "iverilog",
        &[
            "-g2012",
            "-s",
            "tb",
            "-o",
            "sim.vvp",
            "design.sv",
            "-f",
            "filelist.f",
            "tb.sv",
        ],
        dir.path(),
    );
    run("vvp", &["sim.vvp"], dir.path());
}

#[test]
#[should_panic(expected = "stat 'payload' requires a Bool")]
fn counters_reject_multibit_events() {
    let c = Circuit::with_ports("Receiver", &ReceiverIo::ports());
    let io = ReceiverIo::bind(&c);
    let _domain = c.enter_domain(io.domain().unwrap());
    with_stats(|| stats! { receiver.flow { payload => io.req.bits } });
}

const RECEIVER_TB: &str = r#"
module tb;
  bit clock, reset, req_valid, accept;
  reg [7:0] payload;
  Receiver dut(.clock(clock), .reset(reset), .req_valid(req_valid),
               .req_bits(payload), .accept(accept));
  always #5 clock = !clock;
  task tick(input bit rst, valid, ready, input int transfers, stalls, idle);
    reset = rst;
    req_valid = valid;
    accept = ready;
    payload = 8'h80 + transfers + stalls + idle;
    @(negedge clock);
    if (dut.stat_top_rx_req.value !== transfers ||
        dut.stat_top_rx_req_stall.value !== stalls ||
        dut.stat_top_rx_req_idle.value !== idle ||
        dut.stat_top_rx_cycles.value !== transfers + stalls + idle ||
        dut.stat_top_rx_payload.value !== (rst ? 64'd0 : {56'd0, payload}))
      $fatal(1, "bad counts at %0t", $time);
  endtask
  initial begin
    tick(1, 1, 1, 0, 0, 0);
    tick(0, 0, 0, 0, 0, 1);
    tick(0, 0, 1, 0, 0, 2);
    tick(0, 1, 0, 0, 1, 2);
    tick(0, 1, 0, 0, 2, 2);
    tick(0, 1, 1, 1, 2, 2);
    tick(0, 1, 1, 2, 2, 2);
    tick(1, 1, 0, 0, 0, 0);
    $finish;
  end
endmodule
"#;
