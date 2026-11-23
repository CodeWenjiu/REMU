package nzea_sideband

import me.jiuyang.zaozi.{ConstructorApi, TypeImpl}
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.valuetpe.*

/** The architectural CSRs a trap entry or `mret` leaves behind, as the cycle they commit presents them.
  *
  * The core produces it beside the commit trace and the debugger forwards it to the simulator; the reference model
  * cannot see these writes in the commit trace, because a trap is not a retired instruction.
  */
class TrapReport(width: Int) extends Bundle:
    val mepc = Aligned(UInt(width))
    val mcause = Aligned(UInt(width))
    val mstatus = Aligned(UInt(width))
    val is_mret = Aligned(Bool())
