package nzea_core.back

import me.jiuyang.zaozi.{ConstructorApi, TypeImpl}
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.{BpuConfig, TargetPolicy}

class RasUpdate(width: Int) extends Bundle:
    val push = Aligned(Bool())
    val pop = Aligned(Bool())
    val link = Aligned(UInt(width))

// Resolution precedes retirement. A later IRQ or MRET must invalidate the stack even without a training event.
class BpUpdate(width: Int, bpu: Option[BpuConfig]) extends Bundle:
    val ras = Option.when(bpu.exists(_.ras.nonEmpty))(Aligned(new RasUpdate(width)))
    val conditional = Option.when(bpu.exists(_.policy.targets != TargetPolicy.Shared))(Aligned(Bool()))
    val pc = Aligned(UInt(width))
    val taken = Aligned(Bool())
    val target = Aligned(UInt(width))

    /** The direction counter the fetch read for this branch, carried from its fetch: the table's update is a write of
      * the bumped counter, and with the table in a synchronous-read memory the old value cannot be read back at update
      * time, so the fetch reads it once (for the prediction) and the read rides the pipeline back here.
      */
    val pht_count = Aligned(UInt(BpUpdate.phtCountBits))

object BpUpdate:

    /** The direction counter's width: the fetch carries it, the back hands it back, and the table writes it — one
      * declaration, because the three sides cannot drift.
      */
    val phtCountBits: Int = 2
