package nzea_bench

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_top.{NzeaCore, NzeaCoreParameter}
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

class NzeaBenchCoreLayers(parameter: NzeaCoreParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class NzeaBenchCoreIO(parameter: NzeaCoreParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val reset = Flipped(Reset())

class NzeaBenchCoreProbe(parameter: NzeaCoreParameter)
    extends DVBundle[NzeaCoreParameter, NzeaBenchCoreLayers](parameter)

/** The core as another benchmark object: the same boundary and measurement as the tile, without the platform around it.
  */
@generator
object NzeaBenchCore extends Generator[NzeaCoreParameter, NzeaBenchCoreLayers, NzeaBenchCoreIO, NzeaBenchCoreProbe]:
    override def moduleName(parameter: NzeaCoreParameter): String = "NzeaBenchCore"

    def architecture(parameter: NzeaCoreParameter) =
        require(
            parameter.flow.bridges,
            "the bench top is the bridge-flow harness; a synthesis build uses the design's own top"
        )
        val io = summon[Interface[NzeaBenchCoreIO]]
        given ClockScope = ClockScope.posedge(io.clock)

        val cycles =
            parameter.stats
                .child(Bench.Source)
                .stat("cycle", Bench.Region, "cycles the benchmark top has run", !io.reset.asBool)
        cycles.inc(true.B)

        val core = NzeaCore.instantiate(parameter.copy(stats = parameter.stats.child("core")))
        core.io.clock := io.clock
        core.io.reset := io.reset

object NzeaBenchCoreElaborate:

    def withLinked[T](parameter: NzeaCoreParameter)(lower: os.Path => T): T =
        Bench.withLinked(parameter, NzeaBenchCore.moduleName(parameter))(NzeaBenchCore.main)(lower)
