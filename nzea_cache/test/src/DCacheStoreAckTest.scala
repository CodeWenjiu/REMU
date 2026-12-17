package nzea_cache

import nzea_cache.config.{CacheConfig, CacheParameter, CacheStorageKind, CacheWritePolicy, Replacement}
import nzea_rtl.{Elaborate, Lowering, RtlFlow}
import nzea_rtl.bus.AddrRange
import nzea_rtl.stat.StatScope
import utest.*

object DCacheStoreAckTest extends TestSuite:

    private val parameter = CacheParameter(
        addrWidth = 32,
        dataWidth = 32,
        userWidth = 8,
        idWidth = 4,
        config = CacheConfig(2, 2, 8, Replacement.Plru, CacheStorageKind.Registers, CacheWritePolicy.WriteThrough),
        cacheable = Seq(AddrRange(0x1000, 0x1000)),
        outstanding = 4,
        flow = RtlFlow.Yosys,
        stats = StatScope.root
    )

    private val wbParameter = parameter.copy(
        config = CacheConfig(4, 2, 8, Replacement.Plru, CacheStorageKind.Registers, CacheWritePolicy.WriteBack),
        outstanding = 2
    )

    val tests = Tests:
        test("write responses share the load port without losing stalled hits or advancing a miss"):
            val dir = os.temp.dir(prefix = "nzea-dcache-ack")
            try
                Elaborate.withLinked(
                    DCache.moduleName(parameter),
                    dir,
                    cfg => os.write(cfg, upickle.default.write(parameter)),
                    cfg => DCache.main(Array("design", cfg.toString))
                ): circuit =>
                    val rtl = dir / "rtl"
                    Elaborate.verilogInto(circuit, rtl, Lowering.of(parameter.flow))
                    os.write(dir / "tb.sv", testbench)
                    val vvp = dir / "tb.vvp"
                    val sources = os.list(rtl).filter(_.ext == "sv").map(_.toString) :+ (dir / "tb.sv").toString
                    os.proc("iverilog", "-g2012", "-s", "tb", "-o", vvp.toString, sources).call()
                    val out = os.proc("vvp", vvp.toString).call().out.text()
                    assert(out.contains("DCache: PASS"))
            finally os.remove.all(dir)

        test("write-back absorbs store hits and evicts dirty victims on replacement"):
            val dir = os.temp.dir(prefix = "nzea-dcache-wb")
            try
                Elaborate.withLinked(
                    DCache.moduleName(wbParameter),
                    dir,
                    cfg => os.write(cfg, upickle.default.write(wbParameter)),
                    cfg => DCache.main(Array("design", cfg.toString))
                ): circuit =>
                    val rtl = dir / "rtl"
                    Elaborate.verilogInto(circuit, rtl, Lowering.of(wbParameter.flow))
                    os.write(dir / "tb.sv", wbTestbench)
                    val vvp = dir / "tb.vvp"
                    val sources = os.list(rtl).filter(_.ext == "sv").map(_.toString) :+ (dir / "tb.sv").toString
                    os.proc("iverilog", "-g2012", "-s", "tb", "-o", vvp.toString, sources).call()
                    val out = os.proc("vvp", vvp.toString).call().out.text()
                    assert(out.contains("DCacheWB: PASS"))
            finally os.remove.all(dir)

    private val testbench: String =
        """|`timescale 1ns/1ps
           |module tb;
           |  reg clock = 0, resetN = 0;
           |  always #1 clock = ~clock;
           |  reg top_req_valid = 0, top_req_bits_wen, top_resp_ready = 0;
           |  reg [31:0] top_req_bits_addr, top_req_bits_wdata;
           |  reg [3:0] top_req_bits_wstrb, top_req_bits_id;
           |  reg [7:0] top_req_bits_user;
           |  wire top_req_ready, top_resp_valid;
           |  wire [31:0] top_resp_bits_data;
           |  wire [7:0] top_resp_bits_user;
           |  wire [3:0] top_resp_bits_id;
           |  reg bottom_req_ready = 1, bottom_resp_valid = 0;
           |  reg [31:0] bottom_resp_bits_data;
           |  reg [7:0] bottom_resp_bits_user;
           |  reg [3:0] bottom_resp_bits_id;
           |  wire bottom_req_valid, bottom_req_bits_wen, bottom_resp_ready;
           |  wire [31:0] bottom_req_bits_addr, bottom_req_bits_wdata;
           |  wire [3:0] bottom_req_bits_wstrb, bottom_req_bits_id;
           |  wire [7:0] bottom_req_bits_user;
           |  DCache dut(.*);
           |
           |  localparam [31:0] A = 'h1000, B = 'h1008, C = 'h1010;
           |  wire [43:0] response = {top_resp_bits_user, top_resp_bits_id, top_resp_bits_data};
           |  integer requests = 0, responses = 0;
           |  reg stalled = 0;
           |
           |  task send(input [31:0] addr, input [11:0] tag, input [3:0] strb, input [31:0] data);
           |    begin
           |      top_req_bits_addr = addr;
           |      {top_req_bits_user, top_req_bits_id} = tag;
           |      top_req_bits_wen = |strb;
           |      top_req_bits_wstrb = strb;
           |      top_req_bits_wdata = data;
           |      top_req_valid = 1;
           |      do @(posedge clock); while (top_req_ready !== 1);
           |      @(negedge clock);
           |      top_req_valid = 0;
           |    end
           |  endtask
           |
           |  task reply(input [11:0] tag, input [31:0] data);
           |    begin
           |      {bottom_resp_bits_user, bottom_resp_bits_id} = tag;
           |      bottom_resp_bits_data = data;
           |      bottom_resp_valid = 1;
           |      do @(posedge clock); while (bottom_resp_ready !== 1);
           |      @(negedge clock);
           |      bottom_resp_valid = 0;
           |    end
           |  endtask
           |
           |  task stalled_ack(input [11:0] tag, input [31:0] data);
           |    fork
           |      reply(tag, data);
           |      begin
           |        repeat (3) @(negedge clock);
           |        top_resp_ready = 1;
           |      end
           |    join
           |  endtask
           |
           |  task check_request(input [31:0] addr, input [11:0] tag, input [3:0] strb, input [31:0] data);
           |    if ({bottom_req_bits_addr, bottom_req_bits_user, bottom_req_bits_id,
           |         bottom_req_bits_wen, bottom_req_bits_wstrb, bottom_req_bits_wdata} !==
           |        {addr, tag, |strb, strb, data})
           |      $fatal(1, "fabric request %0d: unexpected write=%b addr=%h tag=%h%h data=%h mask=%h",
           |             requests, bottom_req_bits_wen, bottom_req_bits_addr, bottom_req_bits_user,
           |             bottom_req_bits_id, bottom_req_bits_wdata, bottom_req_bits_wstrb);
           |  endtask
           |
           |  task check_response(input [11:0] tag, input [31:0] data);
           |    if (response !== {tag, data})
           |      $fatal(1, "response %0d: got %h expected %h", responses, response, {tag, data});
           |  endtask
           |
           |  always @(posedge clock) if (resetN) begin
           |    if (bottom_req_valid) begin
           |      case (requests)
           |        0: check_request(A, 0, 0, 0);
           |        1: check_request(A+4, 0, 0, 0);
           |        2: check_request(A, 12'h8a2, 4'h5, 32'hdeadbeef);
           |        3: check_request(B, 12'h9b3, 4'hf, 32'h89abcdef);
           |        4: check_request(C, 12'hac7, 4'hf, 32'h12345678);
           |        5: begin
           |          if (responses < 7) $fatal(1, "refill issued before the store ACK drained");
           |          check_request(B, 0, 0, 0);
           |        end
           |        6: check_request(B+4, 0, 0, 0);
           |        7: check_request('h2000, 0, 0, 0);
           |        default: $fatal(1, "extra fabric request");
           |      endcase
           |      if (bottom_req_ready) requests <= requests + 1;
           |    end
           |
           |    if (stalled && top_resp_valid !== 1) $fatal(1, "stalled response withdrawn");
           |    stalled <= top_resp_valid && !top_resp_ready;
           |    if (top_resp_valid) begin
           |      case (responses)
           |        0: check_response(12'h111, 32'h11223344);
           |        1: check_response(12'h8a2, 32'hfeed0001);
           |        2: check_response(12'h224, 32'h11ad33ef);
           |        3: check_response(12'h9b3, 32'hfeed0002);
           |        4: check_response(12'h335, 32'h55667788);
           |        5: check_response(12'h446, 32'h11ad33ef);
           |        6: check_response(12'hed9, 32'hfeed0003);
           |        7: check_response(12'h557, 32'h89abcdef);
           |        8: check_response(12'h668, 32'hcafef00d);
           |        default: $fatal(1, "extra upstream response");
           |      endcase
           |      if (top_resp_ready) responses <= responses + 1;
           |    end
           |    if (bottom_resp_valid && bottom_resp_bits_user[7]) begin
           |      if (top_resp_valid !== 1 || bottom_resp_ready !== (top_resp_ready && top_resp_bits_user[7]))
           |        $fatal(1, "store ACK handshake mismatch");
           |    end else if (top_resp_valid && top_resp_bits_user[7]) $fatal(1, "synthetic store ACK");
           |  end
           |
           |  initial begin
           |    repeat (300) @(posedge clock);
           |    $fatal(1, "timeout: fabric requests=%0d upstream responses=%0d", requests, responses);
           |  end
           |
           |  initial begin
           |    repeat (3) @(negedge clock);
           |    resetN = 1;
           |    send(A, 12'h111, 0, 0);
           |    while (requests < 2) @(negedge clock);
           |    reply(0, 32'h11223344);
           |    while (!top_resp_valid) @(negedge clock);
           |    reply(0, 32'h55667788);
           |    repeat (5) @(negedge clock);
           |    top_resp_ready = 1;
           |    bottom_req_ready = 0;
           |    send(A, 12'h8a2, 4'h5, 32'hdeadbeef);
           |    send(B, 12'h9b3, 4'hf, 32'h89abcdef);
           |    repeat (5) @(negedge clock);
           |    bottom_req_ready = 1;
           |    while (requests < 4) @(negedge clock);
           |
           |    // Inject the first ACK after the hit appears but before its first sampling edge.
           |    top_resp_ready = 0;
           |    send(A, 12'h224, 0, 0);
           |    while (top_resp_valid !== 1) @(negedge clock);
           |    check_response(12'h224, 32'h11ad33ef);
           |    stalled_ack(12'h8a2, 32'hfeed0001);
           |    top_resp_ready = 0;
           |    send(A+4, 12'h335, 0, 0);
           |    send(A, 12'h446, 0, 0);
           |    if (top_resp_valid !== 1) $fatal(1, "hit lost to ACK");
           |    stalled_ack(12'h9b3, 32'hfeed0002);
           |    while (responses < 6) @(negedge clock);
           |
           |    send(C, 12'hac7, 4'hf, 32'h12345678);
           |    send(B, 12'h557, 0, 0);
           |    while (requests < 5) @(negedge clock);
           |    top_resp_ready = 0;
           |    repeat (5) @(negedge clock);
           |    // Distinguish the fabric's returned identity from a replay of the request tag.
           |    stalled_ack(12'hed9, 32'hfeed0003);
           |    while (requests < 7) @(negedge clock);
           |    reply(0, 32'h89abcdef);
           |    reply(0, 32'h76543210);
           |    send('h2000, 12'h668, 0, 0);
           |    while (requests < 8) @(negedge clock);
           |    reply(0, 32'hcafef00d);
           |    while (responses < 9) @(negedge clock);
           |    repeat (8) @(negedge clock);
           |    $display("DCache: PASS");
           |    $finish;
           |  end
           |endmodule
           |""".stripMargin

    private val wbTestbench: String =
        """|`timescale 1ns/1ps
           |module tb;
           |  reg clock = 0, resetN = 0;
           |  always #1 clock = ~clock;
           |  reg top_req_valid = 0, top_req_bits_wen = 0, top_resp_ready = 1;
           |  reg [31:0] top_req_bits_addr = 0, top_req_bits_wdata = 0;
           |  reg [3:0] top_req_bits_wstrb = 0, top_req_bits_id = 0;
           |  reg [7:0] top_req_bits_user = 0;
           |  wire top_req_ready, top_resp_valid;
           |  wire [31:0] top_resp_bits_data;
           |  wire [7:0] top_resp_bits_user;
           |  wire [3:0] top_resp_bits_id;
           |  wire bottom_req_valid, bottom_req_bits_wen, bottom_resp_ready;
           |  wire [31:0] bottom_req_bits_addr, bottom_req_bits_wdata;
           |  wire [3:0] bottom_req_bits_wstrb, bottom_req_bits_id;
           |  wire [7:0] bottom_req_bits_user;
           |  reg bottom_req_ready = 1, bottom_resp_valid = 0;
           |  reg [31:0] bottom_resp_bits_data = 0;
           |  reg [7:0] bottom_resp_bits_user = 0;
           |  reg [3:0] bottom_resp_bits_id = 0;
           |  DCache dut(.*);
           |
           |  reg [31:0] mem [0:255];
           |  integer bottom_writes = 0;
           |  integer i;
           |  always @(posedge clock) begin
           |    if (!resetN) begin
           |      bottom_resp_valid <= 0;
           |    end else begin
           |      if (bottom_resp_valid && bottom_resp_ready) bottom_resp_valid <= 0;
           |      if (bottom_req_valid && bottom_req_ready) begin
           |        bottom_resp_valid <= 1;
           |        bottom_resp_bits_user <= bottom_req_bits_user;
           |        bottom_resp_bits_id <= bottom_req_bits_id;
           |        if (bottom_req_bits_wen) begin
           |          bottom_writes <= bottom_writes + 1;
           |          mem[(bottom_req_bits_addr - 32'h1000) >> 2] <= bottom_req_bits_wdata;
           |          bottom_resp_bits_data <= 0;
           |        end else begin
           |          bottom_resp_bits_data <= mem[(bottom_req_bits_addr - 32'h1000) >> 2];
           |        end
           |      end
           |    end
           |  end
           |
           |  task issue(input [31:0] addr, input wen, input [3:0] strb, input [31:0] wdata, input [7:0] user, output [31:0] rdata);
           |    begin
           |      top_req_bits_addr = addr;
           |      top_req_bits_wen = wen;
           |      top_req_bits_wstrb = strb;
           |      top_req_bits_wdata = wdata;
           |      top_req_bits_user = user;
           |      top_req_bits_id = 0;
           |      top_req_valid = 1;
           |      do @(posedge clock); while (!top_req_ready);
           |      @(negedge clock);
           |      top_req_valid = 0;
           |      do @(posedge clock); while (!top_resp_valid);
           |      if (top_resp_bits_user !== user) $fatal(1, "user mismatch %h != %h", top_resp_bits_user, user);
           |      rdata = top_resp_bits_data;
           |    end
           |  endtask
           |
           |  reg [31:0] got;
           |  initial begin
           |    for (i = 0; i < 256; i = i + 1) mem[i] = 32'h1000_0000 + i;
           |    repeat (4) @(posedge clock);
           |    resetN = 1;
           |    // Fill set 0 way 0 (0x1000) and way 1 (0x1020)
           |    issue(32'h1000, 0, 4'h0, 0, 8'h1, got);
           |    if (got !== 32'h1000_0000) $fatal(1, "fill A mismatch %h", got);
           |    issue(32'h1020, 0, 4'h0, 0, 8'h2, got);
           |    if (got !== 32'h1000_0008) $fatal(1, "fill B mismatch %h", got);
           |    // Store hit on 0x1000: must absorb with ZERO bottom writes
           |    issue(32'h1000, 1, 4'hf, 32'hdead_beef, 8'h3, got);
           |    if (bottom_writes !== 0) $fatal(1, "expected 0 bottom writes on WB hit, got %0d", bottom_writes);
           |    // Load hit on 0x1000 must see new value
           |    issue(32'h1000, 0, 4'h0, 0, 8'h4, got);
           |    if (got !== 32'hdead_beef) $fatal(1, "load after WB store mismatch %h", got);
           |    // Touch 0x1020 so 0x1000 becomes PLRU victim, then load 0x1040 to evict dirty 0x1000
           |    issue(32'h1020, 0, 4'h0, 0, 8'h5, got);
           |    issue(32'h1040, 0, 4'h0, 0, 8'h6, got);
           |    if (got !== 32'h1000_0010) $fatal(1, "fill C mismatch %h", got);
           |    if (bottom_writes !== 2) $fatal(1, "expected 2 eviction beats, got %0d", bottom_writes);
           |    if (mem[0] !== 32'hdead_beef) $fatal(1, "evicted dirty word missing from mem[0]=%h", mem[0]);
           |    $display("DCacheWB: PASS");
           |    $finish;
           |  end
           |endmodule
           |""".stripMargin
