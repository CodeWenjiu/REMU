package nzea_rtl.stdlib

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_rtl.{DumpRegistry, FileList}
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class AsyncRamParameter(width: Int, depth: Int) extends Parameter:
    require(width > 0 && depth >= 2)
    val addressWidth: Int = BigInt(depth - 1).bitLength

given upickle.default.ReadWriter[AsyncRamParameter] = upickle.default.macroRW

class AsyncRamLayers(parameter: AsyncRamParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class AsyncRamIO(parameter: AsyncRamParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val r_addr = Flipped(UInt(parameter.addressWidth))
    val r_data = Aligned(UInt(parameter.width))
    val w_en = Flipped(Bool())
    val w_addr = Flipped(UInt(parameter.addressWidth))
    val w_data = Flipped(UInt(parameter.width))

class AsyncRamProbe(parameter: AsyncRamParameter) extends DVBundle[AsyncRamParameter, AsyncRamLayers](parameter)

case class AsyncRamVerilogParameter() extends VerilogParameter

@generator
object AsyncRamModule
    extends VerilogWrapper[AsyncRamParameter, AsyncRamLayers, AsyncRamIO, AsyncRamProbe, AsyncRamVerilogParameter]:
    override def moduleName(parameter: AsyncRamParameter): String =
        s"AsyncRam_dataWidth${parameter.width}_depth${parameter.depth}"

    override def verilogModuleName(parameter: AsyncRamParameter): String = moduleName(parameter)

    def verilogParameter(parameter: AsyncRamParameter): AsyncRamVerilogParameter = AsyncRamVerilogParameter()

object AsyncRam:
    def verilog(parameter: AsyncRamParameter): String =
        s"""module ${AsyncRamModule.moduleName(parameter)}(
           |  input clock,
           |  input [${parameter.addressWidth - 1}:0] r_addr,
           |  output [${parameter.width - 1}:0] r_data,
           |  input w_en,
           |  input [${parameter.addressWidth - 1}:0] w_addr,
           |  input [${parameter.width - 1}:0] w_data
           |);
           |  reg [${parameter.width - 1}:0] mem [0:${parameter.depth - 1}];
           |  assign r_data = mem[r_addr];
           |  always @(posedge clock) begin
           |    if (w_en) mem[w_addr] <= w_data;
           |  end
           |endmodule
           |""".stripMargin

    def instantiate(parameter: AsyncRamParameter)(using
        Arena,
        Context,
        Block,
        sourcecode.File,
        sourcecode.Line,
        sourcecode.Name.Machine,
        InstanceContext
    ): Instance[AsyncRamIO, AsyncRamProbe] =
        val name = AsyncRamModule.moduleName(parameter)
        DumpRegistry.onEmit(name) { dir =>
            os.makeDir.all(dir)
            os.write.over(dir / s"$name.sv", verilog(parameter))
            FileList.append(dir, Seq(s"$name.sv"))
        }
        AsyncRamModule.instantiate(parameter)
