package nzea_core.front.ifu.bp

import java.lang.foreign.Arena

import me.jiuyang.stdlib.Valid
import me.jiuyang.stdlib.ValidIO
import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.{BpuConfig, BpuStrategy, CoreConfig}
import nzea_core.back.BpUpdate
import nzea_core.isa.Isa
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class BpuParameter(isa: Isa, defaultPc: Long, bpu: Option[BpuConfig]) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)

given upickle.default.ReadWriter[BpuParameter] = upickle.default.macroRW

class BpuLayers(parameter: BpuParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class BpuIO(parameter: BpuParameter) extends HWBundle(parameter):
    private val width = parameter.config.width
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())

    /** The address whose prediction is wanted: the read is issued with it, and the answer is out a cycle later. */
    val lookup_pc = Flipped(UInt(width))

    /** The fall-through of the address being predicted, made by the caller: the pc register's own `pc + 4`, and the
      * composition's default answer.
      */
    val fall_through = Flipped(UInt(width))
    val pred_next_pc = Aligned(UInt(width))

    /** The direction counter the prediction read, for the fetch to carry back as the branch's training evidence. */
    val pred_count = Aligned(UInt(BpUpdate.phtCountBits))

    /** The resolutions to train on; the port follows the config, as it does on the front's end. */
    val update: Option[BundleField[ValidIO[BpUpdate]]] =
        Option.when(parameter.bpu.isDefined)(Flipped(Valid(new BpUpdate(width, parameter.bpu))))

    val ras_clear = Option.when(parameter.bpu.exists(_.ras.nonEmpty))(Flipped(Bool()))

class BpuProbe(parameter: BpuParameter) extends DVBundle[BpuParameter, BpuLayers](parameter)

/** The fetch-side predictor: the configured strategy's tables and the composition that turns them into a next pc.
  *
  * The lookup is a read issued a cycle before its answer is used: the caller addresses the predictor with the pc
  * register's *next* value — the call that updates the register — and the answer is composed out of the tables' own
  * output registers, so next cycle, when that value is the pc, the answer is the prediction for it. A tagged return
  * with a stack target is unconditional; otherwise a taken prediction needs both a direction and a tagged target.
  *
  * The config decides what exists, inside this unit: `None` builds no predictor, and its answer is the fall-through
  * alone — the sequential fetch's prediction, made by this same structure — so this unit is the one place a prediction
  * is made, at every configuration.
  *
  * The tables' own storage holds no reset — a memory entry has no reset value — but what each table *states* is reset:
  * the slots' written and valid bits live in flops and start clear, so a fresh table is exactly the empty one and the
  * very first fetch is predicted the sequential way, whatever the storage the tools hand back starts as.
  */
@generator
object Bpu extends Generator[BpuParameter, BpuLayers, BpuIO, BpuProbe]:
    override def moduleName(parameter: BpuParameter): String = "Bpu"

    def architecture(parameter: BpuParameter) =
        val io = summon[Interface[BpuIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val width = parameter.config.width

        parameter.bpu match
            case Some(config) =>
                val update = io.update.get

                config.strategy match
                    case BpuStrategy.Bimodal(phtEntries, btbEntries) =>
                        val pht = Pht.instantiate(PhtParameter(parameter.isa, parameter.defaultPc, phtEntries))
                        val btb = Btb.instantiate(
                            BtbParameter(parameter.isa, parameter.defaultPc, btbEntries, config.ras.nonEmpty)
                        )

                        pht.io.clock := io.clock
                        pht.io.resetN := io.resetN
                        pht.io.lookup_pc := io.lookup_pc
                        pht.io.update_valid := update.valid
                        pht.io.update_pc := update.bits.pc
                        pht.io.update_taken := update.bits.taken
                        pht.io.update_count := update.bits.pht_count

                        btb.io.clock := io.clock
                        btb.io.resetN := io.resetN
                        btb.io.lookup_pc := io.lookup_pc
                        btb.io.update_valid := update.valid & update.bits.taken
                        btb.io.update_pc := update.bits.pc
                        btb.io.update_target := update.bits.target

                        // Kept whole: this select is the fetch loop's body (the BTB's answer becomes the pc's next
                        // value), and a mapper left to itself folds the wide mux into the cones on either side of it.
                        val taken = pht.io.pred_taken & btb.io.pred_hit
                        val prediction = config.ras match
                            case None => taken ? (btb.io.pred_target, io.fall_through)
                            case Some(stack) =>
                                val ras = Ras.instantiate(RasParameter(width, stack.depth))
                                val action = update.bits.ras.get
                                ras.io.clock := io.clock
                                ras.io.resetN := io.resetN
                                ras.io.clear := io.ras_clear.get
                                ras.io.push := update.valid & action.push
                                ras.io.pop := update.valid & action.pop
                                ras.io.link := action.link
                                btb.io.update_pop.get := action.pop
                                val useStack = btb.io.pred_pop.get & ras.io.valid
                                val target = useStack ? (ras.io.target, btb.io.pred_target)
                                (btb.io.pred_hit & (pht.io.pred_taken | useStack)) ? (target, io.fall_through)
                        io.pred_next_pc := dontTouch(prediction)
                        io.pred_count := pht.io.count

            case None =>
                io.pred_next_pc := io.fall_through
                io.pred_count := 0.U(BpUpdate.phtCountBits)
