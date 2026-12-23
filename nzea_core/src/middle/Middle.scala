package nzea_core.middle

import java.lang.foreign.Arena

import me.jiuyang.stdlib.{Decoupled, ValidIO}
import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.back.{Back, ExecSlot, ForwardBus, ForwardParameter, RetireEvent}
import nzea_core.back.fp.FpuStyle
import nzea_core.config.{CoreConfig, CsrPath}
import nzea_core.front.idu.IduOut
import nzea_core.isa.{CsrType, Gpr, Irq, Isa}
import nzea_core.middle.isu.{Isu, IsuParameter}
import nzea_core.middle.rf.{Rf, RfParameter}
import nzea_core.middle.wbu.{Wbu, WbuParameter}
import nzea_core.stats.Regions
import nzea_rtl.RtlFlow
import nzea_rtl.stat.StatScope
import nzea_rtl.stdlib.{pipelineConnect, FlushBus, FlushHandover}
import nzea_sideband.{CommitTrace, TrapReport}
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

/** The middle's parameter: the design's, the queue's depth — the shape the forward column takes — and the scope its
  * counters hang under. `stats` is the scope the middle sits in, not the middle's own: the module owns the `middle`
  * segment for the stages, so a caller hands over where the block is placed and not the names inside it.
  */
case class MiddleParameter(
    isa: Isa,
    defaultPc: Long,
    flow: RtlFlow,
    lsqDepth: Int,
    stats: StatScope,
    csrPath: CsrPath,
    fpu: FpuStyle
) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)

    val offerCount: Int = ForwardParameter.offerCount(lsqDepth)

given upickle.default.ReadWriter[MiddleParameter] = upickle.default.macroRW

class MiddleLayers(parameter: MiddleParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class MiddleIO(parameter: MiddleParameter) extends HWBundle(parameter):
    private val width = parameter.config.width
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())
    val decoded = Flipped(Decoupled(new IduOut(parameter.config)))

    val moved = Aligned(Decoupled(new ExecSlot(parameter.config)))
    val mem_offset = Aligned(UInt(Back.memOffsetWidth))
    val retire = Flipped(Decoupled(new RetireEvent(width)))
    val forward = Flipped(new ForwardBus(width, parameter.offerCount))
    val irq = Flipped(UInt(32))

    val fp_trace = Option.when(parameter.isa.hasF)(Aligned(ValidIO(new nzea_sideband.FpTrace)))
    val commit = Aligned(ValidIO(new CommitTrace(width, Gpr.indexWidth, CsrType.addrWidth)))

    val flush = Aligned(new FlushBus(width))
    val redirect = Flipped(new FlushBus(width))

    val trap_report = Aligned(ValidIO(new TrapReport(width)))

class MiddleProbe(parameter: MiddleParameter) extends DVBundle[MiddleParameter, MiddleLayers](parameter)

/** In-order middle: the instruction stream's two ends — [[nzea_core.middle.isu.Isu]] and [[nzea_core.middle.wbu.Wbu]] —
  * the elastic register between them, and the register and CSR files they face.
  *
  * The read's uop crosses to the back, which registers it as its own input, executes it, and hands back what these two
  * stages wait on — the slot's pace is the register's room there, the retire stream is the completion path's, the face
  * is the network's. The architectural state — [[nzea_core.middle.rf.Rf]], the two files and the commit's own cycle —
  * sits here, where both stages face it: the read sides are the issue stage's and the write sides the write-back
  * register's.
  *
  * The stage boundaries are declared here, beside the front-end's own (`pipelineConnect`, one per boundary); the units
  * inside the stages are combinational, and every register the pipeline has is one the module that consumes it names —
  * the middle names ID/IS and EX/WB, the back names IS/EX.
  */
@generator
object Middle extends Generator[MiddleParameter, MiddleLayers, MiddleIO, MiddleProbe]:
    override def moduleName(parameter: MiddleParameter): String = "Middle"

    /** The block name the middle's stages' statistics are attributed to; the parent's scope takes it as a segment. */
    val Source: String = "middle"

    def architecture(parameter: MiddleParameter) =
        val io = summon[Interface[MiddleIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val c = parameter.config
        val middleStats = parameter.stats.child(Middle.Source)

        val isu =
            Isu.instantiate(
                IsuParameter(
                    c.isa,
                    c.defaultPc,
                    parameter.flow,
                    parameter.lsqDepth,
                    middleStats,
                    parameter.csrPath,
                    parameter.fpu
                )
            )
        val wbu = Wbu.instantiate(WbuParameter(c.isa, c.defaultPc, parameter.flow, middleStats))
        val rf = Rf.instantiate(RfParameter(c.width, c.isa.hasF))

        isu.io.clock := io.clock
        isu.io.resetN := io.resetN
        wbu.io.clock := io.clock
        wbu.io.resetN := io.resetN
        rf.io.clock := io.clock
        rf.io.resetN := io.resetN

        // Refusing a decoded response on redirect would put the flush path on fetch ready.
        // EX/WB must still commit the instruction that raises the flush.
        pipelineConnect(io.decoded, isu.io.decoded, io.redirect, "idis", FlushHandover.Consume)
        pipelineConnect(io.retire, wbu.io.retire, wbu.io.flush, "exwb", FlushHandover.Ignore)
        io.moved :<>= isu.io.moved
        io.mem_offset := isu.io.decoded.bits.imm.asBits.bits(Back.memOffsetWidth - 1, 0).asUInt

        isu.io.forward :<= io.forward

        // The architectural state both stages face: both read sides are the issue stage's — the register file's two
        // ports and the CSR's one — and both write sides are the retire register's. The reader is the destination side
        // of a read port (its index flows out of it), so the stage's port is the connect's destination — a submodule's
        // output port cannot be one.
        rf.io.lookup.advance := io.decoded.ready
        rf.io.lookup.rs1 := io.decoded.bits.rs1_index
        rf.io.lookup.rs2 := io.decoded.bits.rs2_index
        isu.io.arf_read :<>= rf.io.arf_read
        isu.io.csr_read :<>= rf.io.csr_read
        rf.io.arf_write :<= wbu.io.arf_write
        rf.io.csr_write :<= wbu.io.csr_write
        rf.io.irq := io.irq

        // EX/WB must see both the preceding commit (including trap/mret) and its own CSR write.
        // Only the enables can move across the register; MTIP is sampled at commit.
        val retiring = io.retire.bits
        val writesStatus = retiring.csr_type === CsrType.Mstatus.lit.U(CsrType.width)
        val writesMie = retiring.csr_type === CsrType.Mie.lit.U(CsrType.width)
        val global = writesStatus ? (retiring.csr_data.asBits.bit(3), rf.io.next_mstatus_mie)
        val timer = writesMie ? (retiring.csr_data.asBits.bit(Irq.Mtip), rf.io.next_mie_mtie)
        val timerEnabled = Reg(Bool())
        when(io.retire.fire) { timerEnabled := global & timer }
        wbu.io.irq_take := timerEnabled & io.irq.asBits.bit(Irq.Mtip)
        wbu.io.trap_target := rf.io.trap_target
        wbu.io.mepc := rf.io.mepc
        if c.isa.hasF then
            // ID/IS valid is itself masked by the redirect. Register the fault before raising the redirect.
            val fault = RegInit(false.B)
            fault := isu.io.illegal.get
            isu.io.commit.get := wbu.io.commit.valid
            isu.io.wb.get := wbu.io.commit.bits.rd_value
            isu.io.flush.get := wbu.io.flush.valid | fault
            isu.io.fp_enabled.get := rf.io.fp_enabled.get
            rf.io.fp_dirty.get := isu.io.fp_trace.get.bits.dirty
            rf.io.illegal.get := fault
            rf.io.trap.valid := fault | wbu.io.trap.valid
            rf.io.trap.bits.epc := fault ? (isu.io.decoded.bits.pc, wbu.io.trap.bits.epc)
            io.flush.valid := fault | wbu.io.flush.valid
            io.flush.next_pc := fault ? (rf.io.trap_target, wbu.io.flush.next_pc)
            io.fp_trace.get :<= isu.io.fp_trace.get
        else
            rf.io.trap :<= wbu.io.trap
            io.flush :<= wbu.io.flush
        rf.io.mret := wbu.io.mret

        if parameter.flow.counters then
            val flush = middleStats.stat("flush", Regions.Throughput, "cycles a redirect cancels younger instructions")
            flush.inc(io.redirect.valid)

        io.commit :<= wbu.io.commit
        io.trap_report :<= rf.io.trap_report
