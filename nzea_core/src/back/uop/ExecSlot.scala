package nzea_core.back

import java.lang.foreign.Arena

import me.jiuyang.zaozi.{ConstructorApi, InstanceContext, TypeImpl}
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.CoreConfig
import nzea_core.isa.{Backend, CsrType, Gpr, Srcs}
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

class ExecSlot(config: CoreConfig) extends Bundle:
    val pc = Aligned(UInt(config.width))
    val next_pc = Aligned(UInt(config.width))
    val is_rvc = Option.when(config.isa.hasC)(Aligned(Bool()))
    val pht_count = Aligned(UInt(BpUpdate.phtCountBits))
    val backend = Aligned(UInt(Backend.width))
    val op = Aligned(UInt(OpWindow.width(config)))
    val rd_index = Aligned(UInt(Gpr.indexWidth))
    val jalr_pop = Aligned(Bool())
    val csr_type = Aligned(UInt(CsrType.width))

    val src = Aligned(StaticVec[UInt, Srcs.Arity](UInt(config.width)))

object ExecSlot:

    def fallThrough(u: Referable[ExecSlot], config: CoreConfig)(using
        Arena,
        Context,
        Block,
        sourcecode.File,
        sourcecode.Line,
        sourcecode.Name.Machine,
        InstanceContext
    ): Referable[UInt] =
        val w = config.width
        u.is_rvc.fold[Referable[UInt]](addWrap(u.pc, 4.U(w), w)) { rvc =>
            rvc ? (addWrap(u.pc, 2.U(w), w), addWrap(u.pc, 4.U(w), w))
        }
