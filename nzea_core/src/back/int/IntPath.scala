package nzea_core.back.int

import java.lang.foreign.Arena

import me.jiuyang.stdlib.ValidIO
import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.{BpuConfig, CoreConfig}
import nzea_core.back.{viewOf, BpUpdate, CompletionPlan, CorePlan, ExecSlot, FuTiming, FuView, IntFace, LongPort}
import nzea_core.isa.{CsrType, Gpr, Isa}
import nzea_core.stats.Regions
import nzea_rtl.RtlFlow
import nzea_rtl.stat.StatScope
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class IntPathParameter(
    isa: Isa,
    defaultPc: Long,
    flow: RtlFlow,
    stats: StatScope,
    bpu: Option[BpuConfig],
    lsqDepth: Int,
    exec: ExecPolicy
) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)
    val completion = CompletionPlan(lsqDepth)

given upickle.default.ReadWriter[IntPathParameter] = upickle.default.macroRW

class IntPathLayers(parameter: IntPathParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class IntPathIO(parameter: IntPathParameter) extends HWBundle(parameter):
    private val width = parameter.config.width
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())

    val path = Flipped(new IntFace(parameter.config))
    val memDrained = Flipped(Bool())
    val redirect = Aligned(new FlushBus(width))

    val long = Option.when(parameter.isa.hasM && parameter.lsqDepth > 0)(
        Aligned(new LongPort(width, parameter.completion.tagWidth))
    )

    val resolution = Option.when(parameter.bpu.exists(_.policy.speculative))(Aligned(ValidIO(Bool())))

    /** The resolved branches, for the front's predictor: the branch unit's own wires, registered at the resolve cycle
      * so the tables' write decode hangs off registers rather than off the units' cones; with no predictor there is no
      * one to train, so neither the port nor the registers behind it exist.
      */
    val bp_update: Option[BundleField[ValidIO[BpUpdate]]] =
        Option.when(parameter.bpu.isDefined)(Aligned(ValidIO(new BpUpdate(width, parameter.bpu))))

class IntPathProbe(parameter: IntPathParameter) extends DVBundle[IntPathParameter, IntPathLayers](parameter)

/** Integer execution path: every int unit driven from the held uop, with the resolved branch riding the result (the
  * redirect itself is a pulse even if the queue holds the branch for several cycles).
  *
  * Each unit owns its own op encoding, its own operand use and its own view of the uop (its `XInput.view`), so all this
  * path does is wire the views, merge the results by tag, and gate the completion: ALU, BRU and SYSU are combinational.
  * Queued MUL and DIV reserve a slot on acceptance and share a late result channel.
  */
@generator
object IntPath extends Generator[IntPathParameter, IntPathLayers, IntPathIO, IntPathProbe]:
    override def moduleName(parameter: IntPathParameter): String = "IntPath"

    /** The block name the int path's statistics are attributed to; the parent's scope takes it as a segment. */
    val Source: String = "int"

    def architecture(parameter: IntPathParameter) =
        val io = summon[Interface[IntPathIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val width = parameter.config.width
        val uopValid = io.path.issue.valid
        val uopFirst = io.path.issue.first
        val u = io.path.issue.bits

        val plan = CorePlan(parameter.config)
        val ops = plan.intOps
        val op: Referable[UInt] = u.op

        def selects(caseOf: IntOp): Node[Bool] = ops.isCase(caseOf, op)
        val singleCycle = plan.singleCycle.map(selects).reduce(_ | _)
        val isBru = selects(IntOp.bru)
        val isSysu = selects(IntOp.sysu)

        /** The cycle a branch resolves: a per-instruction event on the uop's first cycle — the combinational unit holds
          * its uop for the whole residence, so counting the level would count one branch once per cycle it is held. A
          * named wire on purpose: the counters, the predictor's training and the waveform's event file (`branch.pulse`
          * beside this one) all address this event by name.
          */
        val branchResolved = Wire(Bool())
        branchResolved := uopFirst & uopValid & isBru

        val aluIn = u.viewOf[AluInput](parameter.config)
        val bruIn = u.viewOf[BruInput](parameter.config)
        val fallThrough = bruIn.fallThrough
        val sysuIn = u.viewOf[SysuInput](parameter.config)
        val jal = bruIn.op === BruOp.JAL.lit.U(BruOp.width)
        val jalr = bruIn.op === BruOp.JALR.lit.U(BruOp.width)
        val linkDest = Gpr.linkRegisters.map(i => u.rd_index === i.U(Gpr.indexWidth)).reduce(_ | _)
        val push = (jal | jalr) & linkDest
        val pop = jalr & u.jalr_pop

        val alu = Alu.instantiate(AluParameter(parameter.config.isa, parameter.config.defaultPc, parameter.exec.alu))
        alu.io.in :<= aluIn
        val earlyAluSelect = parameter.exec.alu == AluStyle.Carry && width == 32
        if earlyAluSelect then
            // A zero op clears data without masking the independent sum used by JALR.
            alu.io.in.op := selects(IntOp.alu) ? (aluIn.op, 0.U(AluOp.set(parameter.isa).width))

        val bru = Bru.instantiate(BruParameter(width, parameter.exec.alu))
        bru.io.in :<= bruIn
        bru.io.in.jalrSum := alu.io.sum

        val sysu = Sysu.instantiate(SysuParameter(width, parameter.isa.hasF))
        sysu.io.in :<= sysuIn

        io.redirect.valid := branchResolved & bru.io.mispredict
        io.redirect.next_pc := bru.io.nextPc

        def mulDivUnits(): (Referable[Bool], Referable[UInt], Referable[UInt]) =
            val idle = (false.B, 0.U(width), 0.U(width))
            if !parameter.isa.hasM then idle
            else
                val m = Mul.instantiate(MulParameter(parameter.isa, parameter.defaultPc, parameter.exec.mul))
                val d = Div.instantiate(DivParameter(parameter.isa, parameter.defaultPc, parameter.exec.div))
                m.io.clock := io.clock
                m.io.resetN := io.resetN
                m.io.in :<= u.viewOf[MulInput](parameter.config)
                d.io.clock := io.clock
                d.io.resetN := io.resetN
                d.io.in :<= u.viewOf[DivInput](parameter.config)
                val mul = uopValid & selects(IntOp.mul)
                val div = uopValid & selects(IntOp.div)
                io.long match
                    case None =>
                        m.io.start := mul & uopFirst
                        d.io.start := div & uopFirst
                        m.io.kill := !mul
                        d.io.kill := !div
                        (m.io.done | d.io.done, m.io.data, d.io.data)
                    case Some(port) =>
                        val tagWidth = parameter.completion.tagWidth
                        val divBusy = RegInit(false.B)
                        val divPending = RegInit(false.B)
                        val divTag = Reg(UInt(tagWidth))
                        val launch = port.ready & !port.kill & io.resetN.asBool
                        val (startMul, mulTag): (Referable[Bool], Referable[UInt]) =
                            if parameter.exec.mul.pipelined then
                                val tag = (0 until parameter.exec.mul.stages).foldLeft(port.tag: Referable[UInt]) {
                                    (prev, _) =>
                                        val r = Reg(UInt(tagWidth))
                                        r := prev
                                        r
                                }
                                (mul & launch, tag)
                            else
                                val mulBusy = RegInit(false.B)
                                val savedTag = Reg(UInt(tagWidth))
                                val fire = mul & launch & !mulBusy
                                when(fire) {
                                    mulBusy := true.B
                                    savedTag := port.tag
                                }
                                when(m.io.done | port.kill) { mulBusy := false.B }
                                (fire, savedTag)
                        val startDiv = div & launch & !divBusy
                        m.io.start := startMul
                        d.io.start := startDiv
                        m.io.kill := port.kill
                        d.io.kill := port.kill
                        port.accepted := startMul | startDiv

                        // The divider holds its result registers until the next start. A collision delays that start,
                        // not the non-stallable multiply pipeline; a full queue eventually stops new multiplies.
                        val divReady = d.io.done | divPending
                        when(startDiv) {
                            divBusy := true.B
                            divTag := port.tag
                        }
                        when((divReady & !m.io.done) | port.kill) { divBusy := false.B }
                        divPending := divReady & m.io.done & !port.kill
                        if parameter.flow.counters then
                            val conflict = parameter.stats.stat(
                                "result_conflict",
                                Regions.Throughput,
                                "cycles a multiply delays a divide result"
                            )
                            conflict.inc(divReady & m.io.done & !port.kill)
                        port.result.valid := (m.io.done | divReady) & !port.kill
                        port.result.bits.tag := m.io.done ? (mulTag, divTag)
                        port.result.bits.data := m.io.done ? (m.io.data, d.io.data)
                        idle

        val (serialDone, mulData, divData) = mulDivUnits()

        /** The result: every unit's value built and the tag picking between them, then the completion and the one-shot
          * result of the uop. The completion is the handshake's valid, held until the slot's pace takes it: a
          * combinational unit is done for as long as its uop sits in the slot — the value is recomputed from that same
          * uop, so the level costs no register — and a serial unit's pulse is latched here while the uop stays. The
          * latch clears when a new uop arrives or the slot empties (a flush), so it belongs to one uop only, and no
          * unit has to know the slot's pace.
          */
        def result(): Unit =
            val unitData: IntOp => Referable[UInt] =
                case IntOp.Alu(_)  => if earlyAluSelect then 0.U(width) else alu.io.data
                case IntOp.Bru(_)  => fallThrough
                case IntOp.Sysu(_) => sysuIn.csrRdata
                case IntOp.Mul(_)  => mulData
                case IntOp.Div(_)  => divData
            val (aluCases, otherCases) = ops.cases.partition { case IntOp.Alu(_) => true; case _ => false }
            // dispatch uses the first case as the default, then tests the rest in priority order.
            val order = otherCases.take(1) ++ aluCases ++ otherCases.drop(1)
            val selected = ops.dispatch(op)(order.map(c => c -> ((_: Node[UInt]) => unitData(c)))*)
            val data: Referable[UInt] =
                if earlyAluSelect then (alu.io.data.asBits | dontTouch(selected.asBits)).asUInt else selected
            val csrNone: Referable[UInt] = CsrType.None.lit.U(CsrType.width)

            // The serial units report a pulse; hold it for as long as the same uop stays in the slot. The hold belongs
            // to the uop that produced it: a new uop's first cycle ignores it, or the uop entering behind a divide would
            // be reported done in the cycle it arrives.
            val serialHeld = RegInit(false.B)
            when(uopFirst | !uopValid) { serialHeld := false.B }
            when(serialDone) { serialHeld := true.B }
            val fence = isSysu & (sysuIn.op === SysuOp.FENCE.lit.U(SysuOp.width))
            val fastDone = singleCycle & (!fence | io.memDrained)
            io.path.done := uopValid & (fastDone | serialDone | (serialHeld & !uopFirst))
            io.path.result.data := data
            // One mux, not two: `isBru & taken` picks the target in the same level the test lands, so the result's next
            // pc does not pay two mux stages for one choice.
            io.path.result.next_pc := (isBru & bru.io.taken) ? (bru.io.target, fallThrough)
            io.path.result.csr_type := isSysu ? (sysu.io.write ? (u.csr_type, csrNone), csrNone)
            io.path.result.csr_data := isSysu ? (sysu.io.write ? (sysu.io.data, 0.U(width)), 0.U(width))
            io.path.result.is_mmio := false.B
            io.path.result.is_mret := isSysu & sysu.io.mret

        result()

        /** The sysu's offer to the readers behind it: the CSR the held uop leaves defined and the value it leaves
          * there. It rides the path's own face rather than the result, because the result is the commit's account —
          * gated by whether the commit stores at all — while a reader behind the uop takes the post-state either way,
          * and it must be there the cycle the uop is held.
          */
        def csrOffer(): Unit =
            io.path.csr_offer.valid := isSysu & sysu.io.leaves
            io.path.csr_offer.bits.csr_type := u.csr_type
            io.path.csr_offer.bits.data := sysu.io.data

        csrOffer()

        /** The predictor's training data: the branch unit's own outcome, registered on the cycle it resolves. The port
          * is the predictor's own — the same config that builds the front's tables builds this end — and every signal
          * already exists; the register is what keeps the tables' write decode (a whole PHT/BTB worth of fanout in the
          * front) off the cones that produce them, the target adder's above all. Training therefore lands one cycle
          * after the resolve it describes: a table reorganizes a round later, which only a self-loop tighter than
          * roughly two cycles could notice.
          */
        def bpTraining(): Unit =
            if parameter.bpu.isDefined then
                io.resolution.foreach { direction =>
                    direction.valid := branchResolved & !jal & !jalr
                    direction.bits := bru.io.taken
                }
                val update = io.bp_update.get
                val updateValid = RegInit(false.B)
                val updatePc = Reg(UInt(width))
                val updateTaken = Reg(Bool())
                val updateTarget = Reg(UInt(width))
                val updateCount = Reg(UInt(BpUpdate.phtCountBits))
                when(branchResolved) {
                    updatePc := u.pc
                    updateTaken := bru.io.taken
                    updateTarget := bru.io.target
                    updateCount := u.pht_count
                }
                updateValid := branchResolved
                update.valid := updateValid
                update.bits.conditional.foreach { conditional =>
                    val isBranch = Reg(Bool())
                    when(branchResolved) { isBranch := !jal & !jalr }
                    conditional := isBranch
                }
                update.bits.pc := updatePc
                update.bits.taken := updateTaken
                update.bits.target := updateTarget
                update.bits.pht_count := updateCount
                update.bits.ras.foreach { ras =>
                    val updatePush = Reg(Bool())
                    val updatePop = Reg(Bool())
                    val updateLink = Reg(UInt(width))
                    when(branchResolved) {
                        updatePush := push
                        updatePop := pop
                    }
                    when(branchResolved & push) { updateLink := fallThrough }
                    ras.push := updatePush
                    ras.pop := updatePop
                    ras.link := updateLink
                }

        bpTraining()

        def counters(): Unit =
            if parameter.flow.counters then
                val branch = parameter.stats.stat("bp_branch", Regions.Bp, "resolved branches")
                val taken = parameter.stats.stat("bp_taken", Regions.Bp, "resolved branches that were taken")
                val mispred = parameter.stats.stat("bp_mispred", Regions.Bp, "branches whose prediction was wrong")
                branch.inc(branchResolved)
                taken.inc(branchResolved & bru.io.taken)
                mispred.inc(io.redirect.valid)
                val classes = Seq(
                    "conditional" -> (!jal & !jalr),
                    "jal" -> (jal & !push),
                    "jalr" -> (jalr & !push & !pop),
                    "call" -> (push & !pop),
                    "return" -> (pop & !push),
                    "coroutine" -> (pop & push)
                )
                for (name, matches) <- classes do
                    val resolved = parameter.stats.stat(s"bp_$name", Regions.Bp, s"resolved $name transfers")
                    val missed =
                        parameter.stats.stat(s"bp_${name}_mispred", Regions.Bp, s"mispredicted $name transfers")
                    resolved.inc(branchResolved & matches)
                    missed.inc(io.redirect.valid & matches)
                parameter.stats.rule(
                    "taken_rate",
                    s"${taken.name} / ${branch.name} * 100",
                    Regions.Bp,
                    "%",
                    2,
                    "share of resolved branches that were taken, the bias a predictor exploits"
                )
                parameter.stats.rule(
                    "accuracy",
                    s"(${branch.name} - ${mispred.name}) / ${branch.name} * 100",
                    Regions.Bp,
                    "%",
                    2,
                    "share of resolved branches predicted correctly"
                )

        counters()
