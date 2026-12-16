package nzea_core.back

import me.jiuyang.zaozi.{ConstructorApi, TypeImpl}
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.isa.CsrType

class PathResult(width: Int) extends Bundle:
    val data = Aligned(UInt(width))
    val next_pc = Aligned(UInt(width))
    val csr_type = Aligned(UInt(CsrType.width))
    val csr_data = Aligned(UInt(width))
    val is_mmio = Aligned(Bool())
    val is_mret = Aligned(Bool())
