package nzea_rtl.stdlib

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class ResetSyncParameter() extends Parameter

given upickle.default.ReadWriter[ResetSyncParameter] = upickle.default.macroRW

class ResetSyncLayers(parameter: ResetSyncParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

/** The synchronizer's ports: the clock it runs on, the raw asynchronous reset (active-low, as a board's button is), and
  * the reset it hands on.
  */
class ResetSyncIO(parameter: ResetSyncParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val rawN = Flipped(Reset())
    val syncN = Aligned(Reset())

class ResetSyncProbe(parameter: ResetSyncParameter) extends DVBundle[ResetSyncParameter, ResetSyncLayers](parameter)

/** Only the asynchronous clears see the raw reset tree. Sampling it on D as well puts combinational logic before the
  * synchronizer (Vivado CDC-10). Release still takes two rising edges.
  */
@generator
object ResetSync extends Generator[ResetSyncParameter, ResetSyncLayers, ResetSyncIO, ResetSyncProbe]:
    override def moduleName(parameter: ResetSyncParameter): String = "ResetSync"

    def architecture(parameter: ResetSyncParameter) =
        val io = summon[Interface[ResetSyncIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.asyncActiveLow(io.rawN)

        val stage0 = RegInit(false.B)
        stage0 := true.B
        val stage1 = RegInit(false.B)
        stage1 := stage0
        io.syncN := stage1.asReset
