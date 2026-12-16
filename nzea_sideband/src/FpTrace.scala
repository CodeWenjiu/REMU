package nzea_sideband

import me.jiuyang.zaozi.{ConstructorApi, TypeImpl}
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.valuetpe.*

class FpTrace extends Bundle:
    val write = Aligned(Bool())
    val rd = Aligned(UInt(5))
    val data = Aligned(UInt(32))
    val fcsr = Aligned(UInt(8))
    val dirty = Aligned(Bool())
