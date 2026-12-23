package nzea_core.middle.rf

import java.lang.foreign.Arena

import me.jiuyang.stdlib.ValidIO
import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.isa.Gpr
import nzea_rtl.stdlib.{AsyncRam, AsyncRamParameter}
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

class ArfWrite(width: Int) extends Bundle:
    val index = Aligned(UInt(Gpr.indexWidth))
    val data = Aligned(UInt(width))

class ArfLookup extends Bundle:
    val advance = Aligned(Bool())
    val rs1 = Aligned(UInt(Gpr.indexWidth))
    val rs2 = Aligned(UInt(Gpr.indexWidth))

class ArfReadPort(width: Int) extends Bundle:
    val index = Flipped(UInt(Gpr.indexWidth))
    val data = Aligned(UInt(width))

case class ArfParameter(width: Int) extends Parameter

given upickle.default.ReadWriter[ArfParameter] = upickle.default.macroRW

class ArfLayers(parameter: ArfParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class ArfIO(parameter: ArfParameter) extends HWBundle(parameter):
    private val width = parameter.width
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())
    val write = Flipped(ValidIO(new ArfWrite(width)))
    val lookup = Flipped(new ArfLookup)
    val rs1 = Aligned(new ArfReadPort(width))
    val rs2 = Aligned(new ArfReadPort(width))

class ArfProbe(parameter: ArfParameter) extends DVBundle[ArfParameter, ArfLayers](parameter)

/** Architectural register file: the two read ports a decode's operand form needs and the one write port the commit
  * drives.
  *
  * Storage only: a read answers what the file holds, and the write lands at the end of its cycle. Anything younger than
  * the file — the write port's own cycle, the instruction still completing — is the forwarding network's to offer, not
  * this file's.
  */
@generator
object Arf extends Generator[ArfParameter, ArfLayers, ArfIO, ArfProbe]:
    override def moduleName(parameter: ArfParameter): String = "Arf"

    def architecture(parameter: ArfParameter) =
        val io = summon[Interface[ArfIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val width = parameter.width

        // Resetting the data array prevents LUTRAM inference. A simultaneous write still wins for its own row.
        val written = Reg(Vec(Gpr.depth - 1, Bool()))
        val valid = (false.B +: (0 until Gpr.depth - 1).map(index => written.ref(index))).toVec
        val write = io.write.valid & (io.write.bits.index =/= 0.U(Gpr.indexWidth))
        for index <- 1 until Gpr.depth do
            when(!io.resetN.asBool) { written(index - 1) := false.B }
            when(write & (io.write.bits.index === index.U(Gpr.indexWidth))) { written(index - 1) := true.B }

        def read(port: Referable[ArfReadPort], next: Referable[UInt]): Unit =
            // ID/IS can stall across a commit. Its cached validity must then follow the held row, not decode.
            val present = Reg(Bool())
            val arriving = (io.resetN.asBool & valid.ref(next)) | (write & (io.write.bits.index === next))
            val held = (io.resetN.asBool & present) | (write & (io.write.bits.index === port.index))
            present := io.lookup.advance ? (arriving, held)
            val ram = AsyncRam.instantiate(AsyncRamParameter(width, Gpr.depth))
            ram.io.clock := io.clock
            ram.io.w_en := write
            ram.io.w_addr := io.write.bits.index
            ram.io.w_data := io.write.bits.data
            ram.io.r_addr := port.index
            port.data := present ? (ram.io.r_data, 0.U(width))

        read(io.rs1, io.lookup.rs1)
        read(io.rs2, io.lookup.rs2)
