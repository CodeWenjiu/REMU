package nzea_device

import nzea_device.devices.{BenchTimer, BenchTimerParameter}
import nzea_rtl.{Elaborate, RtlFlow}
import nzea_rtl.stat.{StatRegistry, StatScope}
import utest.*

/** The step timer end to end: the stores a workload puts around its measured region, the interval they produce, and the
  * aggregates the harness reads afterwards.
  */
object BenchTimerSimTest extends TestSuite:

    val tests = Tests:

        test("the interval between START and STOP reaches the registers and the counter boxes"):
            runTimer(RtlFlow.Verilator)
        test("the synthesis timer serves MMIO without counter boxes"):
            runTimer(RtlFlow.Yosys)

    private def writeConfig(cfg: os.Path, flow: RtlFlow): Unit =
        BenchTimer.main(
            Array(
                "config",
                cfg.toString,
                "--addrWidth",
                "32",
                "--dataWidth",
                "32",
                "--userWidth",
                "4",
                "--idWidth",
                "1",
                "--base",
                "2097152",
                "--size",
                "32",
                "--stats",
                "bench_timer",
                "--flow",
                flow.segment
            )
        )

    private def runTimer(flow: RtlFlow): Unit =
        val parameter = BenchTimerParameter(32, 32, 4, 1, 0x200000L, 0x20L, StatScope(Seq("bench_timer")), flow)
        val dir = os.temp.dir(prefix = "nzea-bench-timer")
        try
            val verilog = Elaborate.withLinked(
                BenchTimer.moduleName(parameter),
                dir,
                cfg => writeConfig(cfg, flow),
                cfg => BenchTimer.main(Array("design", cfg.toString))
            )(
                Elaborate.verilog(
                    _,
                    // iverilog rejects the `automatic` locals firtool emits; this option hoists them to module scope.
                    Seq("--lowering-options=disallowPackedArrays,noAlwaysComb,disallowLocalVariables")
                )
            )
            os.write(dir / "BenchTimer.sv", verilog)
            val boxes = if flow.counters then
                val names = StatRegistry.declaredCounters.map(_.name).toSet
                val aggregates = Seq("steps", "last", "max", "min", "sum")
                val buckets = (0 until 32).map(i => f"bucket_$i%02d")
                assert(names == (aggregates ++ buckets).map("stat_bench_timer_" + _).toSet)
                StatRegistry.emitBoxes(dir).map(dir / _)
            else
                assert(StatRegistry.declaredCounters.isEmpty, !verilog.contains("stat_bench_timer_"))
                Seq.empty
            os.write(dir / "tb.sv", testbench)
            val vvp = dir / "tb.vvp"
            os.proc(
                Seq("iverilog", "-g2012", "-o", vvp.toString) ++
                    Option.when(flow.counters)("-DCOUNTERS") ++
                    Seq(dir / "BenchTimer.sv").map(_.toString) ++
                    boxes.map(_.toString) ++
                    Seq((dir / "tb.sv").toString)
            ).call()
            val run = os.proc("vvp", vvp.toString).call()
            if !run.out.text().contains("BENCH_TIMER: PASS") then
                println(run.out.text())
                println(run.err.text())
            assert(run.out.text().contains("BENCH_TIMER: PASS"))
        finally os.remove.all(dir)

    private val testbench: String =
        """|`timescale 1ns/1ps
           |
           |module tb;
           |  reg clock = 0;
           |  always #5 clock = ~clock;
           |
           |  reg resetN = 0;
           |  reg bus_req_valid = 0;
           |  reg [31:0] bus_req_bits_addr = 0;
           |  reg [31:0] bus_req_bits_wdata = 0;
           |  reg bus_req_bits_wen = 0;
           |  reg [3:0] bus_req_bits_wstrb = 0;
           |  reg [3:0] bus_req_bits_user = 0;
           |  reg bus_req_bits_id = 0;
           |  reg bus_resp_ready = 1;
           |
           |  wire bus_req_ready;
           |  wire bus_resp_valid;
           |  wire [31:0] bus_resp_bits_data;
           |  wire [3:0] bus_resp_bits_user;
           |  wire bus_resp_bits_id;
           |
           |  BenchTimer dut (
           |      .clock(clock),
           |      .resetN(resetN),
           |      .bus_req_valid(bus_req_valid),
           |      .bus_req_ready(bus_req_ready),
           |      .bus_req_bits_addr(bus_req_bits_addr),
           |      .bus_req_bits_wdata(bus_req_bits_wdata),
           |      .bus_req_bits_wen(bus_req_bits_wen),
           |      .bus_req_bits_wstrb(bus_req_bits_wstrb),
           |      .bus_req_bits_user(bus_req_bits_user),
           |      .bus_req_bits_id(bus_req_bits_id),
           |      .bus_resp_valid(bus_resp_valid),
           |      .bus_resp_ready(bus_resp_ready),
           |      .bus_resp_bits_data(bus_resp_bits_data),
           |      .bus_resp_bits_user(bus_resp_bits_user),
           |      .bus_resp_bits_id(bus_resp_bits_id)
           |  );
           |
           |  localparam [31:0] START = 32'h0020_0000;
           |  localparam [31:0] STOP  = 32'h0020_0004;
           |  localparam [31:0] STEPS = 32'h0020_0008;
           |  localparam [31:0] LAST  = 32'h0020_000c;
           |  localparam [31:0] MAX   = 32'h0020_0010;
           |  localparam [31:0] MIN   = 32'h0020_0014;
           |  localparam [31:0] SUM   = 32'h0020_0018;
           |
           |  integer errors = 0;
           |  reg [31:0] got = 0;
           |
           |  task automatic send(input [31:0] addr, input wen, input [31:0] wdata);
           |    begin
           |      @(negedge clock);
           |      bus_req_valid = 1;
           |      bus_req_bits_addr = addr;
           |      bus_req_bits_wen = wen;
           |      bus_req_bits_wdata = wdata;
           |      bus_req_bits_wstrb = 4'hf;
           |      @(posedge clock);
           |      if (bus_req_ready !== 1'b1) $fatal(1, "request stalled at %08x", addr);
           |    end
           |  endtask
           |
           |  task automatic req(input [31:0] addr, input wen, input [31:0] wdata);
           |    begin
           |      send(addr, wen, wdata);
           |      @(negedge clock);
           |      bus_req_valid = 0;
           |      bus_req_bits_wen = 0;
           |      if (!bus_resp_valid) begin
           |        $display("no response for %08x", addr);
           |        errors = errors + 1;
           |      end
           |      got = bus_resp_bits_data;
           |      @(posedge clock);
           |    end
           |  endtask
           |
           |  task automatic check(input [31:0] addr, input [31:0] want);
           |    begin
           |      req(addr, 1'b0, 32'h0);
           |      if (got !== want) begin
           |        $display("check %08x: want %0d, got %0d", addr, want, got);
           |        errors = errors + 1;
           |      end
           |    end
           |  endtask
           |
           |  initial begin
           |    repeat (4) @(posedge clock);
           |    resetN = 1;
           |    repeat (2) @(negedge clock);
           |
           |    check(STEPS, 0);
           |    check(LAST, 0);
           |
           |    req(START, 1'b1, 32'h0);
           |    req(STOP, 1'b1, 32'h0);
           |    check(STEPS, 0);
           |    check(LAST, 0);
           |    check(SUM, 0);
           |
           |    req(START, 1'b1, 32'h0);
           |    repeat (3) @(posedge clock);
           |    req(STOP, 1'b1, 32'h0);
           |    check(LAST, 5);
           |    check(STEPS, 1);
           |    check(SUM, 5);
           |    check(MAX, 5);
           |    check(MIN, 5);
           |`ifdef COUNTERS
           |    if (dut.stepsStat.stat_bench_timer_steps !== 1) begin
           |      $display("steps box: want 1, got %0d", dut.stepsStat.stat_bench_timer_steps);
           |      errors = errors + 1;
           |    end
           |`endif
           |
           |    req(START, 1'b1, 32'h0);
           |    repeat (1) @(posedge clock);
           |    req(STOP, 1'b1, 32'h0);
           |    check(LAST, 3);
           |    check(SUM, 8);
           |    check(MAX, 5);
           |    check(MIN, 3);
           |
           |    req(START, 1'b1, 32'h0);
           |    repeat (5) @(posedge clock);
           |    req(STOP, 1'b1, 32'h0);
           |    check(LAST, 7);
           |    check(SUM, 15);
           |    check(MAX, 7);
           |    check(MIN, 3);
           |    check(STEPS, 3);
           |`ifdef COUNTERS
           |    if (dut.sumStat.stat_bench_timer_sum !== 15) begin
           |      $display("sum box: want 15, got %0d", dut.sumStat.stat_bench_timer_sum);
           |      errors = errors + 1;
           |    end
           |
           |    // 5 and 7 cycles land in the 4..7 bucket, 3 cycles in 2..3; the warmup's 2 cycles is not counted.
           |    if (dut.bucket00.stat_bench_timer_bucket_00 !== 0) begin
           |      $display("bucket 00: want 0, got %0d", dut.bucket00.stat_bench_timer_bucket_00);
           |      errors = errors + 1;
           |    end
           |    if (dut.bucket01.stat_bench_timer_bucket_01 !== 1) begin
           |      $display("bucket 01: want 1, got %0d", dut.bucket01.stat_bench_timer_bucket_01);
           |      errors = errors + 1;
           |    end
           |    if (dut.bucket02.stat_bench_timer_bucket_02 !== 2) begin
           |      $display("bucket 02: want 2, got %0d", dut.bucket02.stat_bench_timer_bucket_02);
           |      errors = errors + 1;
           |    end
           |    if (dut.bucket03.stat_bench_timer_bucket_03 !== 0) begin
           |      $display("bucket 03: want 0, got %0d", dut.bucket03.stat_bench_timer_bucket_03);
           |      errors = errors + 1;
           |    end
           |
           |`endif
           |
           |    send(START, 1'b1, 32'h0);
           |    req(STOP, 1'b1, 32'h0);
           |    check(LAST, 1);
           |    check(STEPS, 4);
           |    check(SUM, 16);
           |    check(MAX, 7);
           |    check(MIN, 1);
           |`ifdef COUNTERS
           |    if (dut.bucket00.stat_bench_timer_bucket_00 !== 1)
           |      $fatal(1, "one-cycle interval not counted in bucket 00");
           |`endif
           |    if (errors == 0) $display("BENCH_TIMER: PASS");
           |    else $display("BENCH_TIMER: FAIL (%0d errors)", errors);
           |    $finish;
           |  end
           |endmodule
           |""".stripMargin
