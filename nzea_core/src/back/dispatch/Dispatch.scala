package nzea_core.back

import java.lang.foreign.Arena

import me.jiuyang.stdlib.ValidIO
import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.CoreConfig
import nzea_core.isa.{Backend, Isa}
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class DispatchParameter(isa: Isa, defaultPc: Long) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)

given upickle.default.ReadWriter[DispatchParameter] = upickle.default.macroRW

/** What the dispatch's merge concluded about the held uop: whether it is finished — with the value it produced — and
  * whether its slot may move on. The two are separate facts: a memory op's slot is released when its request is
  * accepted, long before its answer lands.
  */
class Merged(width: Int) extends Bundle:
    val complete = Aligned(ValidIO(new PathResult(width)))
    val release = Aligned(Bool())

class DispatchLayers(parameter: DispatchParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class DispatchIO(parameter: DispatchParameter) extends HWBundle(parameter):
    val issue = Flipped(new IssueSlot(new ExecSlot(parameter.config)))

    val int = Aligned(new IntFace(parameter.config))
    val mem = Aligned(new MemFace(parameter.config))

    val merged = Aligned(new Merged(parameter.config.width))

class DispatchProbe(parameter: DispatchParameter) extends DVBundle[DispatchParameter, DispatchLayers](parameter)

@generator
object Dispatch extends Generator[DispatchParameter, DispatchLayers, DispatchIO, DispatchProbe]:
    override def moduleName(parameter: DispatchParameter): String = "Dispatch"

    def architecture(parameter: DispatchParameter) =
        val io = summon[Interface[DispatchIO]]
        val isMem = io.issue.bits.backend === Backend.MEM.lit.U(Backend.width)

        io.int.issue.valid := io.issue.valid & !isMem
        io.int.issue.first := io.issue.first & !isMem
        io.int.issue.bits :<= io.issue.bits
        io.mem.issue.valid := io.issue.valid & isMem
        io.mem.issue.first := io.issue.first & isMem
        io.mem.issue.bits :<= io.issue.bits

        // Each path qualifies its own completion and release with issue.valid, including late load hits.
        io.merged.complete.valid := io.int.done | io.mem.done
        io.merged.release := io.int.done | io.mem.slotRelease
        when(isMem) { io.merged.complete.bits :<= io.mem.result }
            .otherwise { io.merged.complete.bits :<= io.int.result }
