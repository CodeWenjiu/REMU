package nzea_bench

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_tile.{NzeaTile, NzeaTileParameter}
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

class NzeaBenchTileLayers(parameter: NzeaTileParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class NzeaBenchTileIO(parameter: NzeaTileParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val reset = Flipped(Reset())

class NzeaBenchTileProbe(parameter: NzeaTileParameter)
    extends DVBundle[NzeaTileParameter, NzeaBenchTileLayers](parameter)

/** The tile as one benchmark object: the bench top owns the boundary and the measurement, the tile keeps its own shape.
  * The parameter is the tile's, read only for its flow and to give its counters a scope; the bench layer does not
  * interpret the design's knobs (caches, predictor, clock) and must not grow fields for them.
  */
@generator
object NzeaBenchTile extends Generator[NzeaTileParameter, NzeaBenchTileLayers, NzeaBenchTileIO, NzeaBenchTileProbe]:
    override def moduleName(parameter: NzeaTileParameter): String = "NzeaBenchTile"

    def architecture(parameter: NzeaTileParameter) =
        require(
            parameter.flow.bridges,
            "the bench top is the bridge-flow harness; a synthesis build uses the design's own top"
        )
        val io = summon[Interface[NzeaBenchTileIO]]
        given ClockScope = ClockScope.posedge(io.clock)

        val cycles =
            parameter.stats
                .child(Bench.Source)
                .stat("cycle", Bench.Region, "cycles the benchmark top has run", !io.reset.asBool)
        cycles.inc(true.B)

        val tile = NzeaTile.instantiate(parameter.copy(stats = parameter.stats.child("tile")))
        tile.io.field[Clock]("clock") := io.clock
        tile.io.field[Reset]("reset") := io.reset

object NzeaBenchTileElaborate:

    def withLinked[T](parameter: NzeaTileParameter)(lower: os.Path => T): T =
        Bench.withLinked(parameter, NzeaBenchTile.moduleName(parameter))(NzeaBenchTile.main)(lower)
