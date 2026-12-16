package nzea_core.front.ifu.bp

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class RasParameter(width: Int, depth: Int) extends Parameter:
    require(depth > 0)

given upickle.default.ReadWriter[RasParameter] = upickle.default.macroRW

class RasLayers(parameter: RasParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class RasIO(parameter: RasParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())
    val clear = Flipped(Bool())
    val push = Flipped(Bool())
    val pop = Flipped(Bool())
    val link = Flipped(UInt(parameter.width))
    val valid = Aligned(Bool())
    val target = Aligned(UInt(parameter.width))

class RasProbe(parameter: RasParameter) extends DVBundle[RasParameter, RasLayers](parameter)

@generator
object Ras extends Generator[RasParameter, RasLayers, RasIO, RasProbe]:
    override def moduleName(parameter: RasParameter): String = "Ras"

    def architecture(parameter: RasParameter) =
        val io = summon[Interface[RasIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val depth = parameter.depth
        val ptrW = math.max(1, log2Ceil(depth))
        val cntW = log2Ceil(depth + 1)
        val entries = Reg(Vec(depth, UInt(parameter.width - 2)))
        val top = RegInit(0.U(ptrW))
        val count = RegInit(0.U(cntW))
        val last = (depth - 1).U(ptrW)
        val above = (top === last) ? (0.U(ptrW), addWrap(top, 1.U(ptrW), ptrW))
        val below = (top === 0.U(ptrW)) ? (last, subWrap(top, 1.U(ptrW), ptrW))
        val valid = count =/= 0.U(cntW)
        val pop = io.pop & valid
        val write = pop ? (top, above)
        val link = Node(io.link.asBits).bits(parameter.width - 1, 2).asUInt
        val increment = addWrap(count, 1.U(cntW), cntW)
        val decrement = subWrap(count, 1.U(cntW), cntW)

        when(io.push) {
            entries.ref(write) := link
            top := write
        }
        when(io.push & !pop & (count =/= depth.U(cntW))) { count := increment }
        when(pop & !io.push) {
            top := below
            count := decrement
        }
        when(io.clear) { count := 0.U(cntW) }
        io.valid := valid
        io.target := (entries.ref(top).asBits ## 0.B(2)).asUInt
