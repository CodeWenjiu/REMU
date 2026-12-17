package nzea_core.front

import nzea_core.{Core, CoreParameter}
import nzea_core.given
import nzea_core.back.mem.DbusUser
import nzea_core.config.CoreProfile
import nzea_core.front.ifu.IbusUser
import nzea_core.isa.Isa
import nzea_rtl.RtlFlow
import nzea_rtl.stat.StatScope
import utest.*

object RvcSimTest extends TestSuite:

    private val halfwords: Seq[Int] = Seq(
        0x4529, // 0x80000000: c.li a0, 10          -> x10 = 10
        0x0593, // 0x80000002: addi a1, a0, 5 (lo)  -> x11 = 15 (unaligned 32b)
        0x0055, // 0x80000004: addi a1, a0, 5 (hi)
        0x952e, // 0x80000006: c.add a0, a1         -> x10 = 25
        0x051d, // 0x80000008: c.addi a0, 7         -> x10 = 32
        0xa011, // 0x8000000a: c.j +4               -> 0x8000000e (unaligned target)
        0x4501, // 0x8000000c: c.li a0, 0           (skipped)
        0x0506, // 0x8000000e: c.slli a0, 1         -> x10 = 64
        0x2019, // 0x80000010: c.jal +6             -> 0x80000016, ra = 0x80000012
        0x862a, // 0x80000012: c.mv a2, a0          -> x12 = 67
        0xa019, // 0x80000014: c.j +6               -> 0x8000001a
        0x050d, // 0x80000016: c.addi a0, 3         -> x10 = 67
        0x8082, // 0x80000018: c.jr ra              -> 0x80000012 (unaligned return)
        0xe211, // 0x8000001a: c.bnez a2, +4        -> 0x8000001e
        0x4601, // 0x8000001c: c.li a2, 0           (skipped)
        0x0693, // 0x8000001e: addi a3, a2, 33 (lo) -> x13 = 100 (unaligned 32b)
        0x0216, // 0x80000020: addi a3, a2, 33 (hi)
        0xa001 // 0x80000022: c.j +0               (halt loop)
    )

    private val words: Seq[Long] =
        halfwords.grouped(2).map(g => (g(0) & 0xffffL) | ((g.lift(1).getOrElse(0) & 0xffffL) << 16)).toSeq

    private val tbSource: String =
        """`timescale 1ns/1ps
          |module rvc_tb #(parameter integer IU = 102, parameter integer DU = 4);
          |  reg clock = 0;
          |  reg resetN = 0;
          |  always #5 clock = ~clock;
          |
          |  reg [31:0] imem [0:15];
          |  initial $readmemh("rvc.hex", imem);
          |
          |  wire ibus_req_valid;
          |  wire [31:0] ibus_req_bits_addr;
          |  wire [IU-1:0] ibus_req_bits_user;
          |  wire ibus_req_bits_id;
          |  reg ibus_resp_valid = 0;
          |  wire ibus_resp_ready;
          |  reg [31:0] ibus_resp_bits_data = 0;
          |  reg [IU-1:0] ibus_resp_bits_user = 0;
          |  reg ibus_resp_bits_id = 0;
          |
          |  wire dbus_req_valid;
          |  wire [31:0] dbus_req_bits_addr;
          |  wire dbus_req_bits_write;
          |  wire [31:0] dbus_req_bits_data;
          |  wire [3:0] dbus_req_bits_mask;
          |  wire [DU-1:0] dbus_req_bits_user;
          |  wire dbus_req_bits_id;
          |  reg dbus_resp_valid = 0;
          |  wire dbus_resp_ready;
          |  reg [31:0] dbus_resp_bits_data = 0;
          |  reg [DU-1:0] dbus_resp_bits_user = 0;
          |  reg dbus_resp_bits_id = 0;
          |
          |  wire commit_valid;
          |  wire [31:0] commit_next_pc;
          |  wire [4:0] commit_rd;
          |  wire [31:0] commit_wdata;
          |
          |  Core dut (
          |    .clock(clock),
          |    .resetN(resetN),
          |    .ibus_req_valid(ibus_req_valid),
          |    .ibus_req_ready(!ibus_resp_valid || ibus_resp_ready),
          |    .ibus_req_bits_addr(ibus_req_bits_addr),
          |    .ibus_req_bits_user(ibus_req_bits_user),
          |    .ibus_req_bits_id(ibus_req_bits_id),
          |    .ibus_resp_valid(ibus_resp_valid),
          |    .ibus_resp_ready(ibus_resp_ready),
          |    .ibus_resp_bits_data(ibus_resp_bits_data),
          |    .ibus_resp_bits_user(ibus_resp_bits_user),
          |    .ibus_resp_bits_id(ibus_resp_bits_id),
          |    .dbus_req_valid(dbus_req_valid),
          |    .dbus_req_ready(!dbus_resp_valid || dbus_resp_ready),
          |    .dbus_req_bits_addr(dbus_req_bits_addr),
          |    .dbus_req_bits_wen(dbus_req_bits_write),
          |    .dbus_req_bits_wdata(dbus_req_bits_data),
          |    .dbus_req_bits_wstrb(dbus_req_bits_mask),
          |    .dbus_req_bits_user(dbus_req_bits_user),
          |    .dbus_req_bits_id(dbus_req_bits_id),
          |    .dbus_resp_valid(dbus_resp_valid),
          |    .dbus_resp_ready(dbus_resp_ready),
          |    .dbus_resp_bits_data(dbus_resp_bits_data),
          |    .dbus_resp_bits_user(dbus_resp_bits_user),
          |    .dbus_resp_bits_id(dbus_resp_bits_id),
          |    .commit_msg_valid(commit_valid),
          |    .commit_msg_bits_next_pc(commit_next_pc),
          |    .commit_msg_bits_rd_index(commit_rd),
          |    .commit_msg_bits_rd_value(commit_wdata),
          |    .irq(32'b0)
          |  );
          |
          |  wire ibus_fire = ibus_req_valid && (!ibus_resp_valid || ibus_resp_ready);
          |  wire dbus_fire = dbus_req_valid && (!dbus_resp_valid || dbus_resp_ready);
          |  always @(posedge clock) begin
          |    if (!resetN) begin
          |      ibus_resp_valid <= 0;
          |      dbus_resp_valid <= 0;
          |    end else begin
          |      if (ibus_fire) begin
          |        ibus_resp_valid <= 1;
          |        ibus_resp_bits_data <= imem[(ibus_req_bits_addr - 32'h80000000) >> 2];
          |        ibus_resp_bits_user <= ibus_req_bits_user;
          |        ibus_resp_bits_id <= ibus_req_bits_id;
          |      end else if (ibus_resp_ready) begin
          |        ibus_resp_valid <= 0;
          |      end
          |      if (dbus_fire) begin
          |        dbus_resp_valid <= 1;
          |        dbus_resp_bits_data <= 32'b0;
          |        dbus_resp_bits_user <= dbus_req_bits_user;
          |        dbus_resp_bits_id <= dbus_req_bits_id;
          |      end else if (dbus_resp_ready) begin
          |        dbus_resp_valid <= 0;
          |      end
          |    end
          |  end
          |
          |  reg [31:0] regs [0:31];
          |  integer i, cyc;
          |  initial begin
          |    for (i = 0; i < 32; i = i + 1) regs[i] = 0;
          |    repeat (4) @(posedge clock);
          |    resetN = 1;
          |    for (cyc = 0; cyc < 300; cyc = cyc + 1) begin
          |      @(posedge clock);
          |      if (commit_valid) begin
          |        if (commit_rd != 0) regs[commit_rd] = commit_wdata;
          |        if (commit_next_pc == 32'h80000022) begin
          |          if (regs[10] == 32'd67 && regs[11] == 32'd15 && regs[12] == 32'd67 && regs[13] == 32'd100 && regs[1] == 32'h80000012) begin
          |            $display("RVC_SIM PASS a0=%0d a1=%0d a2=%0d a3=%0d ra=%h", regs[10], regs[11], regs[12], regs[13], regs[1]);
          |            $finish;
          |          end else begin
          |            $display("RVC_SIM FAIL a0=%0d a1=%0d a2=%0d a3=%0d ra=%h", regs[10], regs[11], regs[12], regs[13], regs[1]);
          |            $fatal(1);
          |          end
          |        end
          |      end
          |    end
          |    $display("RVC_SIM TIMEOUT");
          |    $fatal(1);
          |  end
          |endmodule
          |""".stripMargin

    val tests = Tests:
        test("rv32imc executes compressed, spanning 32-bit, and unaligned branch/call/ret instructions"):
            val dir = os.temp.dir(prefix = "nzea-rvc-sim")
            try
                val knobs = CoreProfile.Ppa.resolve
                val p = CoreParameter(
                    Isa("riscv32imc"),
                    0x80000000L,
                    RtlFlow.Yosys,
                    Seq("0x100000:0x1000"),
                    knobs.bypass,
                    knobs.bpu,
                    knobs.lsqDepth,
                    StatScope.root,
                    knobs.exec,
                    knobs.power,
                    knobs.csrPath,
                    knobs.mem,
                    knobs.fpu,
                    knobs.front,
                    knobs.issue
                )
                os.write(dir / "parameter.json", upickle.default.write(p))
                os.write(dir / "rvc.hex", words.map(w => f"$w%08x").mkString("\n") + "\n")
                os.write(dir / "rvc_tb.sv", tbSource)
                val java = os.Path(sys.props("java.home")) / "bin" / "java"
                os.proc(
                    java,
                    "--enable-native-access=ALL-UNNAMED",
                    s"-Djava.library.path=${sys.props("java.library.path")}",
                    "-cp",
                    sys.props("nzea.core.testClasspath"),
                    "nzea_core.CoreSimDesign"
                ).call(cwd = dir, timeout = 30000)
                os.proc(
                    "iverilog",
                    "-g2012",
                    "-s",
                    "rvc_tb",
                    "-o",
                    "rvc.vvp",
                    "-f",
                    "filelist.f",
                    s"-Prvc_tb.IU=${IbusUser.userWidth(32)}",
                    s"-Prvc_tb.DU=${DbusUser.userWidth}",
                    "rvc_tb.sv"
                ).call(cwd = dir)
                val run = os.proc("vvp", "rvc.vvp").call(cwd = dir, timeout = 10000)
                println(run.out.text().trim)
                assert(run.out.text().contains("RVC_SIM PASS"))
            finally os.remove.all(dir)
