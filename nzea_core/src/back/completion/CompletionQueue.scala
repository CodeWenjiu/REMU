package nzea_core.back

import java.lang.foreign.Arena

import me.jiuyang.stdlib.{Decoupled, ValidIO}
import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.{CoreConfig, CsrPath}
import nzea_core.back.mem.{DbusUser, LsuData, LsuOp, MemOp, MemPolicy, QueueResponse}
import nzea_core.isa.{Backend, CsrType, Gpr, Isa}
import nzea_core.stats.Regions
import nzea_rtl.RtlFlow
import nzea_rtl.stat.StatScope
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class CompletionQueueParameter(
    isa: Isa,
    defaultPc: Long,
    depth: Int,
    flow: RtlFlow,
    stats: StatScope,
    csrPath: CsrPath,
    mem: MemPolicy
) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)
    val completion = CompletionPlan(depth)
    require(depth > 0, "blocking configurations have no queue")

given upickle.default.ReadWriter[CompletionQueueParameter] = upickle.default.macroRW

class CompletionQueueLayers(parameter: CompletionQueueParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class CompletionQueueEntry(config: CoreConfig, perEntryCsr: Boolean, mem: MemPolicy) extends Bundle:
    val next_pc = Aligned(UInt(config.width))
    val rd_index = Aligned(UInt(Gpr.indexWidth))
    val data = Aligned(UInt(config.width))
    val csr_type = Aligned(UInt(CsrType.width))
    val csr_data = Option.when(perEntryCsr)(Aligned(UInt(config.width)))
    val is_mmio = Aligned(Bool())
    val is_mret = Aligned(Bool())
    val ownsRd = Aligned(Bool())
    val done = Aligned(Bool())
    val valid = Aligned(Bool())
    val memory = Aligned(Bool())
    val tag = Aligned(UInt(DbusUser.tagWidth))
    val offset = Option.when(!mem.lsuFormatInLsu)(Aligned(UInt(LsuData.offsetWidth(config.width))))
    val op = Option.when(!mem.lsuFormatInLsu)(Aligned(UInt(LsuOp.set(config.isa).width)))
    val bufferedStore = Option.when(mem.storeBufferDepth > 0)(Aligned(Bool()))

/** What the bypass network sees of one entry: the queue exports a view instead of the whole entry, so the network's
  * ports carry only what it reads.
  */
class QueueEntryView(width: Int) extends Bundle:
    val valid = Aligned(Bool())
    val done = Aligned(Bool())
    val gpr_valid = Aligned(Bool())
    val rd_index = Aligned(UInt(Gpr.indexWidth))
    val data = Aligned(UInt(width))
    val csr_type = Aligned(UInt(CsrType.width))
    val csr_data = Aligned(UInt(width))

class QueueView(width: Int, depth: Int) extends Bundle:
    val entries = Aligned(Vec(depth, new QueueEntryView(width)))

class CompletionQueueIO(parameter: CompletionQueueParameter) extends HWBundle(parameter):
    private val width = parameter.config.width
    private val depth = parameter.depth
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())

    val issue = Flipped(new IssueSlot(new ExecSlot(parameter.config)))

    val complete = Flipped(ValidIO(new PathResult(width)))

    val slotRelease = Flipped(Bool())

    val reqTag = Flipped(UInt(DbusUser.tagWidth))
    val offset = Option.when(!parameter.mem.lsuFormatInLsu)(Flipped(UInt(LsuData.offsetWidth(width))))
    val storePush = Option.when(parameter.mem.storeBufferDepth > 0)(Flipped(Bool()))
    val commitStore = Option.when(parameter.mem.storeBufferDepth > 0)(Aligned(Bool()))

    val resp = Flipped(ValidIO(new QueueResponse(width)))

    /** The flush event the middle's write-back stage sources: everything behind the retiring head is dropped. */
    val flush = Flipped(new FlushBus(width))

    val canAccept = Aligned(Bool())

    /** MRET redirects at retirement, unlike an ordinary jump. */
    val flushRisk = Aligned(Bool())
    val irrevocable = Aligned(Bool())

    val retire = Aligned(Decoupled(new RetireEvent(width)))

    val entries = Aligned(Vec(depth, new QueueEntryView(width)))
    val tail = Aligned(UInt(parameter.completion.tagWidth))
    val late = Option.when(parameter.isa.hasM)(Flipped(ValidIO(new TaggedResult(width, parameter.completion.tagWidth))))

class CompletionQueueProbe(parameter: CompletionQueueParameter)
    extends DVBundle[CompletionQueueParameter, CompletionQueueLayers](parameter)

/** The completion queue: the core's in-order record of instructions that have executed but not retired — one entry per
  * instruction in flight.
  *
  * The execute slot is a single-cycle residence for everything the units can finish in a cycle, and an entry is what
  * outlives it: an instruction is written when the slot releases it and retires from the head, in program order, once
  * its entry is done. A late integer result names its reserved physical slot. A load uses a separate bus tag because
  * the bus can answer after the slot has been flushed and reassigned.
  *
  * The answer is routed by tag, never by position: responses may interleave across slaves, and a flushed load's answer
  * must drain without completing anything — a stale tag finds no occupied, unfinished entry.
  */
@generator
object CompletionQueue
    extends Generator[CompletionQueueParameter, CompletionQueueLayers, CompletionQueueIO, CompletionQueueProbe]:
    override def moduleName(parameter: CompletionQueueParameter): String = "CompletionQueue"

    /** The block name the queue's statistics are attributed to; the parent's scope takes it as a segment. */
    val Source: String = "completion_queue"

    def architecture(parameter: CompletionQueueParameter) =
        val io = summon[Interface[CompletionQueueIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val width = parameter.config.width
        val depth = parameter.depth
        val ptrW = parameter.completion.tagWidth

        val lsuOps = LsuOp.set(parameter.config.isa)
        val memOps = MemOp.set(parameter.config.isa)
        val lsuOp: Node[UInt] = memOps.payload(io.issue.bits.op)
        val isMem = io.issue.bits.backend === Backend.MEM.lit.U(Backend.width)

        val perEntryCsr = parameter.csrPath == CsrPath.PerEntry
        val entries = Reg(Vec(depth, new CompletionQueueEntry(parameter.config, perEntryCsr, parameter.mem)))
        val sidebandCsrData = Option.when(!perEntryCsr)(Reg(UInt(width)))

        val head = RegInit(0.U(ptrW))
        val tail = RegInit(0.U(ptrW))
        val occupied = (0 until depth).map(i => entries.ref(i).valid)
        val nonEmpty = occupied.foldLeft(false.B: Referable[Bool])(_ | _)
        val full = occupied.foldLeft(true.B: Referable[Bool])(_ & _)
        val headNext = addWrap(head, 1.U(ptrW), ptrW)
        val tailNext = addWrap(tail, 1.U(ptrW), ptrW)

        io.tail := tail
        // Even a popping head can take an interrupt in EX/WB next cycle. Wait for that boundary.
        io.irrevocable := !nonEmpty

        def flushRisk(): Referable[Bool] =
            (0 until depth)
                .map { index =>
                    val entry = entries.ref(index)
                    entry.valid & entry.is_mret
                }
                .foldLeft(false.B: Referable[Bool])(_ | _)
        io.flushRisk := flushRisk()

        val push = io.slotRelease
        val headEntry = entries.ref(head)
        val headValid = headEntry.valid
        val headDone = headEntry.done
        val pop = headValid & headDone & !io.flush.valid & io.retire.ready
        io.commitStore.foreach(_ := pop & headEntry.bufferedStore.get)
        // A full queue already implies headValid; keep the head-valid mux off issue ready.
        val canAccept = !full | (headDone & !io.flush.valid & io.retire.ready)
        io.canAccept := canAccept
        io.retire.valid := headValid & headDone & !io.flush.valid
        io.retire.bits.next_pc := headEntry.next_pc
        io.retire.bits.rd_index := headEntry.rd_index
        io.retire.bits.data := headEntry.data
        io.retire.bits.csr_type := headEntry.csr_type
        io.retire.bits.csr_data := headEntry.csr_data.getOrElse(sidebandCsrData.get)
        io.retire.bits.is_mmio := headEntry.is_mmio
        io.retire.bits.is_mret := headEntry.is_mret

        def writeEntry(): Unit =
            val record = RetireEvent.of(width, io.complete.bits, io.issue.bits.rd_index)
            val writesCsr = record.csr_type =/= CsrType.None.lit.U(CsrType.width)
            // An occupied tail is the head of a full queue. If ready and done it will pop or be flushed;
            // only push makes the speculative payload visible, so the wide enables need no global flush or pace.
            for index <- 0 until depth do
                val entry = entries.ref(index)
                val writable = !entry.valid | (entry.done & io.retire.ready)
                when((tail === index.U(ptrW)) & writable) {
                    entry.data := record.data
                    entry.next_pc := record.next_pc
                    entry.rd_index := record.rd_index
                    entry.csr_type := record.csr_type
                    entry.csr_data.foreach(_ := record.csr_data)
                    entry.is_mmio := record.is_mmio
                    entry.is_mret := record.is_mret
                    entry.memory := isMem
                    entry.tag := io.reqTag
                    entry.offset.foreach(_ := io.offset.get)
                    entry.op.foreach(_ := lsuOp)
                }
            sidebandCsrData.foreach { reg =>
                when(io.complete.valid & canAccept & writesCsr) { reg := record.csr_data }
            }
            when(push) {
                for index <- 0 until depth do
                    val entry = entries.ref(index)
                    when(entry.rd_index === io.issue.bits.rd_index) { entry.ownsRd := false.B }
                    when(tail === index.U(ptrW)) {
                        entry.ownsRd := io.issue.bits.rd_index =/= 0.U(Gpr.indexWidth)
                        entry.done := io.complete.valid
                        entry.valid := true.B
                        entry.bufferedStore.foreach(_ := io.storePush.get)
                    }
                tail := tailNext
            }

        def answerLoad(): Unit =
            for index <- 0 until depth do
                val entry = entries.ref(index)
                val hit = entry.valid & entry.memory & !entry.done & (entry.tag === io.resp.bits.tag)
                val value: Referable[UInt] =
                    if parameter.mem.lsuFormatInLsu then io.resp.bits.data
                    else LsuData.loadWord(width, io.resp.bits.data, entry.offset.get, entry.op.get, lsuOps).asUInt
                when(io.resp.valid & hit) {
                    entry.data := value
                    entry.done := true.B
                }

        // Capture the caller's when block; using the enclosing block would clear every entry unconditionally.
        def invalidate(index: Int)(using Block): Unit =
            val entry = entries.ref(index)
            entry.valid := false.B
            entry.ownsRd := false.B

        def retireHead(): Unit =
            when(pop) {
                for index <- 0 until depth do when(head === index.U(ptrW)) { invalidate(index) }
                head := headNext
            }

        def clearOnFlush(): Unit =
            when(io.flush.valid) {
                for index <- 0 until depth do invalidate(index)
                tail := head
            }

        def exportEntries(): Unit =
            for index <- 0 until depth do
                val entry = entries.ref(index)
                io.entries.ref(index).valid := entry.valid
                io.entries.ref(index).done := entry.done
                io.entries.ref(index).gpr_valid := entry.ownsRd
                io.entries.ref(index).rd_index := entry.rd_index
                io.entries.ref(index).data := entry.data
                io.entries.ref(index).csr_type := entry.csr_type
                io.entries.ref(index).csr_data := entry.csr_data.getOrElse(sidebandCsrData.get)

        def answerInteger(): Unit =
            for result <- io.late do
                for index <- 0 until depth do
                    val entry = entries.ref(index)
                    val hit = result.valid & (result.bits.tag === index.U(ptrW))
                    when(hit & entry.valid & !entry.memory & !entry.done) {
                        entry.data := result.bits.data
                        entry.done := true.B
                    }

        // When full, pop and push use the same index. The newly allocated record must win.
        retireHead()
        writeEntry()
        answerLoad()
        answerInteger()
        clearOnFlush()
        when(!io.resetN.asBool) {
            for index <- 0 until depth do
                invalidate(index)
                entries.ref(index).done := false.B
        }
        exportEntries()

        def counters(): Unit =
            val full = parameter.stats.stat("full", Regions.Throughput, "cycles the queue cannot take an entry")
            val busy = parameter.stats.stat("busy", Regions.Throughput, "cycles the queue holds an instruction")
            val blocked =
                parameter.stats.stat("blocked", Regions.Throughput, "cycles the head waits for its value")
            full.inc(!io.canAccept)
            busy.inc(nonEmpty)
            blocked.inc(headValid & !headDone & !io.flush.valid)

        if parameter.flow.counters then counters()
