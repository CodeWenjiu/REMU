package nzea_core.middle.isu

import java.lang.foreign.Arena

import me.jiuyang.stdlib.{Decoupled, ValidIO}
import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.back.fp.{FpIssue, FpIssueParameter, FpuStyle}
import nzea_sideband.FpTrace
import nzea_core.config.{CoreConfig, CsrPath}
import nzea_core.front.idu.IduOut
import nzea_core.isa.{Gpr, Isa}
import nzea_core.back.{ExecSlot, ForwardBus, ForwardParameter}
import nzea_core.middle.rf.{ArfPort, CsrPort}
import nzea_core.stats.Regions
import nzea_rtl.RtlFlow
import nzea_rtl.stat.StatScope
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class IsuParameter(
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

given upickle.default.ReadWriter[IsuParameter] = upickle.default.macroRW

class IsuLayers(parameter: IsuParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class IsuIO(parameter: IsuParameter) extends HWBundle(parameter):
    private val width = parameter.config.width
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())

    val commit = Option.when(parameter.isa.hasF)(Flipped(Bool()))
    val wb = Option.when(parameter.isa.hasF)(Flipped(UInt(width)))
    val flush = Option.when(parameter.isa.hasF)(Flipped(Bool()))
    val fp_enabled = Option.when(parameter.isa.hasF)(Flipped(Bool()))
    val illegal = Option.when(parameter.isa.hasF)(Aligned(Bool()))
    val fp_trace = Option.when(parameter.isa.hasF)(Aligned(ValidIO(new FpTrace)))

    val decoded = Flipped(Decoupled(new IduOut(parameter.config)))

    val moved = Aligned(Decoupled(new ExecSlot(parameter.config)))

    /** The register file's read side, from the reader's view. rs1 is port 0, rs2 port 1. */
    val arf_read = Flipped(StaticVec[ArfPort, 2](new ArfPort(width)))

    val csr_read = Flipped(new CsrPort(width))

    val forward = Flipped(new ForwardBus(width, parameter.offerCount))

class IsuProbe(parameter: IsuParameter) extends DVBundle[IsuParameter, IsuLayers](parameter)

/** The issue stage: the register read and the assembly, combinational, between the middle's two elastic registers.
  *
  * The ID/IS and IS/EX registers are not this unit's — they are declared one level up, beside every other stage
  * boundary, which is the rule the front-end follows around its decode — and this unit is what sits between them: it
  * reads the ID/IS register and fills the IS/EX register's write side, whose read side belongs to the execute stage.
  * The operands come already placed from [[nzea_core.middle.isu.OperandRead]]; this unit packs them into the `moved`
  * payload.
  */
@generator
object Isu extends Generator[IsuParameter, IsuLayers, IsuIO, IsuProbe]:
    override def moduleName(parameter: IsuParameter): String = "Isu"

    def architecture(parameter: IsuParameter) =
        val io = summon[Interface[IsuIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val read =
            OperandRead.instantiate(
                OperandReadParameter(parameter.isa, parameter.defaultPc, parameter.lsqDepth, parameter.csrPath)
            )

        read.io.clock := io.clock
        read.io.resetN := io.resetN
        read.io.decoded :<= io.decoded.bits
        io.arf_read.ref(0).index := read.io.rs1_index
        io.arf_read.ref(1).index := read.io.rs2_index
        read.io.rs1_data := io.arf_read.ref(0).data
        read.io.rs2_data := io.arf_read.ref(1).data
        read.io.rs1_commit_hit := io.arf_read.ref(0).commit_hit
        read.io.rs2_commit_hit := io.arf_read.ref(1).commit_hit
        read.io.csr_read :<>= io.csr_read

        read.io.forward :<= io.forward

        val dec = io.decoded.bits
        io.moved.bits.pc := dec.pc
        io.moved.bits.next_pc := dec.next_pc
        io.moved.bits.is_rvc.zip(dec.is_rvc).foreach((o, i) => o := i)
        io.moved.bits.pht_count := dec.pht_count
        val permitted: Referable[Bool] = if parameter.isa.hasF then
            nzea_rtl.DumpRegistry.onEmit("fp32")(FpIssue.emit)
            val fp = FpIssue.instantiate(FpIssueParameter(parameter.fpu))
            val width = 5
            val outstanding = RegInit(0.U(width))
            val commit = io.commit.get
            val issued = io.moved.fire
            when(issued & !commit) { outstanding := constAdder(outstanding, 1, width) }
            when(commit & !issued) { outstanding := subWrap(outstanding, 1.U(width), width) }
            when(io.flush.get) { outstanding := 0.U(width) }
            val csrBusy = (0 until parameter.offerCount)
                .map(i => io.forward.csr_offers.ref(i).valid)
                .foldLeft(false.B: Referable[Bool])(_ | _)
            fp.io.clock := io.clock
            fp.io.resetN := io.resetN
            fp.io.flush := io.flush.get
            fp.io.valid := io.decoded.valid
            fp.io.drained := outstanding === 0.U(width)
            fp.io.csrBusy := csrBusy
            fp.io.outstanding := outstanding
            fp.io.issue := issued
            fp.io.commit := commit
            fp.io.enabled := io.fp_enabled.get
            fp.io.op := dec.fp_op.get
            fp.io.inst := dec.fp_inst.get
            fp.io.rs1 := io.arf_read.ref(0).data
            fp.io.csrSource := read.io.src_a
            fp.io.wb := io.wb.get
            io.illegal.get := fp.io.illegal
            val trace = io.fp_trace.get
            trace.valid := fp.io.traceValid
            trace.bits.write := fp.io.traceWrite
            trace.bits.rd := fp.io.traceRd
            trace.bits.data := io.wb.get
            trace.bits.fcsr := fp.io.traceCsr
            trace.bits.dirty := fp.io.dirty
            io.moved.bits.src.ref(0) := fp.io.compute ? (fp.io.value, read.io.src_a)
            io.moved.bits.src.ref(1) := fp.io.csr ? (fp.io.oldCsr, read.io.src_b)
            io.moved.bits.src.ref(2) := fp.io.store ? (fp.io.storeData, read.io.src_c)
            fp.io.ready
        else
            io.moved.bits.src.ref(0) := read.io.src_a
            io.moved.bits.src.ref(1) := read.io.src_b
            io.moved.bits.src.ref(2) := read.io.src_c
            true.B
        io.moved.bits.backend := dec.backend
        io.moved.bits.op := dec.op
        io.moved.bits.rd_index := dec.rd_index
        val linkBase = Gpr.linkRegisters.map(i => dec.rs1_index === i.U(Gpr.indexWidth)).reduce(_ | _)
        io.moved.bits.jalr_pop := linkBase & (dec.rs1_index =/= dec.rd_index)
        io.moved.bits.csr_type := read.io.csr_type

        // The handover: ID/IS is consumed when the read has placed the payload's operands — the read owns that test,
        // including the in-flight writers it had to wait for — and the register below reports room: its own accept side
        // already carries the flush rule, so a handover the flush refuses never reaches here. The uop moves in that
        // cycle, so the register presents it the next one.
        io.decoded.ready := io.moved.ready & read.io.ready & permitted
        io.moved.valid := io.decoded.fire

        def counters(): Unit =
            val candidate = io.decoded.valid & io.moved.ready
            val wait =
                parameter.stats.stat("operand_wait", Regions.Throughput, "cycles a payload waits for its own operands")
            wait.inc(candidate & !read.io.ready)
            if parameter.isa.hasF then
                val fpWait = parameter.stats.stat(
                    "fp_wait",
                    Regions.Throughput,
                    "cycles the FP issue gate blocks a payload with ready operands"
                )
                fpWait.inc(candidate & read.io.ready & !permitted)

        if parameter.flow.counters then counters()
