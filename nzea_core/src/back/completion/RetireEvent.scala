package nzea_core.back

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.isa.{CsrType, Gpr}
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

/** The resolved next PC survives until retirement for the trace and interrupt EPC, not a second redirect. */
class RetireEvent(width: Int) extends Bundle:
    val next_pc = Aligned(UInt(width))
    val rd_index = Aligned(UInt(Gpr.indexWidth))
    val data = Aligned(UInt(width))
    val csr_type = Aligned(UInt(CsrType.width))
    val csr_data = Aligned(UInt(width))
    val is_mmio = Aligned(Bool())
    val is_mret = Aligned(Bool())

object RetireEvent:

    def of(width: Int, result: Referable[PathResult], rdIndex: Referable[UInt])(using
        Arena,
        Context,
        Block,
        sourcecode.File,
        sourcecode.Line,
        sourcecode.Name.Machine,
        InstanceContext
    ): Wire[RetireEvent] =
        val event = Wire(new RetireEvent(width))
        event.next_pc := result.next_pc
        event.rd_index := rdIndex
        event.data := result.data
        event.csr_type := result.csr_type
        event.csr_data := result.csr_data
        event.is_mmio := result.is_mmio
        event.is_mret := result.is_mret

        event
