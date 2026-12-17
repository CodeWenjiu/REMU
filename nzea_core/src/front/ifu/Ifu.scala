package nzea_core.front.ifu

import java.lang.foreign.Arena

import me.jiuyang.stdlib.Valid
import me.jiuyang.stdlib.ValidIO
import me.jiuyang.stdlib.default.{*, given}
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import me.jiuyang.stdlib.Decoupled
import nzea_core.config.{BpuConfig, CoreConfig, Predecode}
import nzea_core.back.BpUpdate
import nzea_core.front.ifu.bp.{Bpu, BpuParameter, JumpPredecode}
import nzea_core.isa.Isa
import nzea_rtl.bus.LiteBusRO
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

/** One fetch result: the pc the word was read from, the word itself, the pc the fetch stream goes on with — the
  * prediction, not the fall-through — the instruction's own fall-through, and the direction counter the prediction
  * read.
  */
class FetchedInst(width: Int) extends Bundle:
    val pc = Aligned(UInt(width))
    val inst = Aligned(UInt(32))
    val next_pc = Aligned(UInt(width))
    val fall_through = Aligned(UInt(width))
    val pht_count = Aligned(UInt(BpUpdate.phtCountBits))

case class IfuParameter(isa: Isa, defaultPc: Long, bpu: Option[BpuConfig]) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)

given upickle.default.ReadWriter[IfuParameter] = upickle.default.macroRW

class IfuLayers(parameter: IfuParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class IfuIO(parameter: IfuParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())
    val ibus = Aligned(Ifu.busType(parameter.config))

    /** The flush event, seen from the fetcher's side: `next_pc` is where it restarts, and the event starts a new epoch.
      */
    val redirect = Flipped(new FlushBus(parameter.config.width))

    val resolution = Option.when(parameter.bpu.exists(_.policy.speculative))(Flipped(ValidIO(Bool())))

    /** The predictor's training, when a predictor is built: the port follows the config, as it does on the back's end.
      */
    val bp_update: Option[BundleField[ValidIO[BpUpdate]]] =
        Option.when(parameter.bpu.isDefined)(Flipped(Valid(new BpUpdate(parameter.config.width, parameter.bpu))))

    val issued = Option.when(parameter.bpu.exists(_.strategy.historyBits > 0))(Flipped(Bool()))
    val ras_clear = Option.when(parameter.bpu.exists(_.ras.nonEmpty))(Flipped(Bool()))

    val out = Aligned(Decoupled(new FetchedInst(parameter.config.width)))

class IfuProbe(parameter: IfuParameter) extends DVBundle[IfuParameter, IfuLayers](parameter)

/** In-order fetcher: `pc`, one request at a time, and the prediction that steers it.
  *
  * Both the redirect's `next_pc` and the prediction steer the pc, and a redirect starts a new epoch; a response of a
  * killed stream is consumed and digested (the epoch check lowers `out.valid`), never refused, so no request is left
  * dangling on the bus. The fetcher never gates on reset: it asks and lets the slave refuse, so the pc only moves on a
  * real transfer.
  *
  * The predictor is addressed with the pc register's *next* value — the same signal that updates the register — and
  * answers a cycle later, out of its own registers, for the pc the register will hold then: that answer is both the
  * register's next value and the prediction the request carries.
  */
@generator
object Ifu extends Generator[IfuParameter, IfuLayers, IfuIO, IfuProbe]:
    override def moduleName(parameter: IfuParameter): String = "Ifu"

    /** Fetch bus shape: address and data are the ISA word width. Every request is id 0 — a fetch stream is one class of
      * traffic, and cancellation travels in the user field rather than in the id.
      */
    val busIdWidth: Int = 1

    def busType(config: CoreConfig) =
        new LiteBusRO(config.width, config.width, IbusUser.userWidth(config.width), busIdWidth)

    def architecture(parameter: IfuParameter) =
        val io = summon[Interface[IfuIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val width = parameter.config.width
        // The platform's reset pc, masked to the register width: a BigInt shift, because `1L << 64` wraps around in a Long.
        val pcReset = BigInt(parameter.config.defaultPc) & ((BigInt(1) << width) - 1)
        val pc = RegInit(pcReset.U(width))
        // Increment the current PC in parallel with branch resolution, not the late redirect mux output.
        val fallThrough = constAdder(pc, 4, width)
        val epoch = RegInit(0.U(IbusUser.epochBits))

        // With no predictor the prediction is the fall-through alone, so the config only decides what the answer is
        // worth.
        val bpu = Bpu.instantiate(BpuParameter(parameter.config.isa, parameter.config.defaultPc, parameter.bpu))

        // Fetch follows the memory path's contract: the request carries the word address and the fetch picks the
        // 32-bit group the pc points at out of the answered word, so no slave is ever asked for a misaligned access.
        // Instructions are 4-byte aligned, so only group starts are reachable — `i & ~3` keeps every entry of the
        // select a valid slice.
        val lanes = width / 8
        val offsetWidth = log2Ceil(lanes)
        val pcBits: Node[Bits] = Node(pc.asBits)
        val wordAddr: Node[UInt] = (pcBits.bits(width - 1, offsetWidth) ## 0.B(offsetWidth)).asUInt
        // The group comes from the response's own pc: a response arrives a cycle after its request, when the register has
        // already moved on.
        val respPc: Node[UInt] = IbusUser.pcOf(io.ibus.resp.bits.user, width)
        val respNextPc: Node[UInt] = IbusUser.nextPcOf(io.ibus.resp.bits.user, width)
        val respPcBits: Node[Bits] = Node(respPc.asBits)
        val offset: Node[UInt] = respPcBits.bits(offsetWidth - 1, 0).asUInt
        val rdata: Node[Bits] = Node(io.ibus.resp.bits.data.asBits)
        val inst: Node[UInt] =
            muxTree(offset, (0 until lanes).map(i => rdata.bits((i & ~3) * 8 + 31, (i & ~3) * 8))).asUInt

        val mode = parameter.bpu.fold(Predecode.Off)(_.policy.predecode)
        val late = bpu.io.late_taken.map(_ => Wire(Bool()))
        val branch = Node(inst.asBits).bits(6, 0).asUInt === 0x63.U(7)
        val hasCorrection = mode != Predecode.Off || late.nonEmpty
        val earlyRestart = parameter.bpu.exists(_.policy.earlyRestart)
        val predecodeRedirect = Option.when(hasCorrection && !earlyRestart)(RegInit(false.B))
        io.ibus.req.bits.addr := wordAddr
        io.ibus.req.bits.user := IbusUser.pack(pc, bpu.io.pred_next_pc, fallThrough, epoch, bpu.io.pred_count)
        io.ibus.req.bits.id := 0.U(Ifu.busIdWidth)

        // `out.ready` is the only condition on accepting a response: a fetch from a killed stream is consumed and digested
        // (out.valid stays low) instead of being refused, so no request is left dangling on the bus.
        io.ibus.resp.ready := io.out.ready
        val current = IbusUser.epochOf(io.ibus.resp.bits.user, width) === epoch
        // A correction consumes its instruction. Suppress the younger response until the epoch changes.
        val available = io.ibus.resp.valid & current & !io.redirect.valid
        io.out.valid := predecodeRedirect.fold[Referable[Bool]](available)(r => available & !r)
        val fall = IbusUser.fallThroughOf(io.ibus.resp.bits.user, width)
        val fastTaken = Option.when(earlyRestart && late.nonEmpty)(Wire(Bool()))
        val disagreement = Option.when(earlyRestart && late.nonEmpty && bpu.io.advance.nonEmpty)(Wire(Bool()))
        val predictedTaken = fastTaken.fold[Referable[Bool]](respNextPc =/= fall)(identity)
        val revised = late.map { taken =>
            val bits = Node(inst.asBits)
            val offset =
                (fill(width - 12, bits.bit(31)) ## bits.bit(7).asBits ## bits.bits(30, 25) ## bits.bits(11, 8) ## 0.B(
                    1
                )).asUInt
            val target = prefixAdder(respPc, offset, false.B, width)
            val distinct = offset =/= 4.U(width)
            val direction = taken & distinct
            // A correction always reverses the saved prediction. Choose its destination before TAGE answers.
            val (change, destination) = disagreement match
                case Some(diff) => (distinct ? (diff, predictedTaken), predictedTaken ? (fall, target))
                case None       => (direction ^ predictedTaken, direction ? (target, fall))
            (branch & change, destination, direction)
        }
        val correction = Option.when(hasCorrection) {
            val jump = Option.when(mode != Predecode.Off)(
                JumpPredecode(mode, width, inst, respPc, predictedTaken, io.out.fire, io.redirect.valid)
            )
            val (steer, target) = revised match
                case Some((change, destination, _)) =>
                    jump match
                        case Some((early, address)) => (change | early, branch ? (destination, address))
                        case None                   => (change, destination)
                case None => jump.get
            io.out.bits.next_pc := steer ? (target, respNextPc)
            if earlyRestart then (dontTouch(io.ibus.resp.valid & current & steer), target)
            else
                val redirect = predecodeRedirect.get
                val address = Reg(UInt(width))
                address := target
                redirect := io.out.fire & steer
                (redirect, address)
        }
        if correction.isEmpty then io.out.bits.next_pc := respNextPc
        val request = correction.map(c => !c._1).getOrElse(true.B)
        val space = Wire(Bool())
        if io.issued.isEmpty then space := true.B
        io.ibus.req.valid := request & space

        // Kept whole, like the predictor's own select: this is the fetch loop's body — the prediction becomes the pc's
        // next value — and a mapper left to itself folds the wide mux into the cones on either side of it.
        val advance = if earlyRestart then space & io.ibus.req.ready else io.ibus.req.fire
        val step = advance ? (bpu.io.pred_next_pc, pc)
        val predicted = if earlyRestart then dontTouch(step) else step
        val speculative = correction.fold[Referable[UInt]](predicted) { (valid, target) =>
            dontTouch(valid ? (target, predicted))
        }
        val nextPc = dontTouch(io.redirect.valid ? (io.redirect.next_pc, speculative))
        pc := nextPc

        bpu.io.clock := io.clock
        bpu.io.resetN := io.resetN
        bpu.io.update.zip(io.bp_update).foreach((update, port) => update :<= port)
        bpu.io.ras_clear.zip(io.ras_clear).foreach((port, clear) => port := clear)
        // The read address is the pc register's next value: next cycle's register, one cycle early.
        bpu.io.lookup_pc := nextPc
        bpu.io.advance.foreach(_ := advance)

        bpu.io.fall_through := fallThrough

        // A stalled response holds its snapshot and epoch. Park fetch at its target until decode accepts it.
        val restart = correction.fold[Referable[Bool]](io.redirect.valid) { (valid, _) =>
            io.redirect.valid | (if earlyRestart then valid & io.out.ready else valid)
        }
        io.issued.foreach { issued =>
            val config = parameter.bpu.get
            io.resolution.foreach { direction =>
                val h = config.strategy.historyBits
                def append(bits: Referable[UInt], valid: Referable[Bool], taken: Referable[Bool]): Node[UInt] =
                    val shifted = (bits.asBits ## taken.asBits).bits(h - 1, 0).asUInt
                    valid ? (shifted, bits)
                val resolved = RegInit(0.U(h))
                val confirmed = append(resolved, direction.valid, direction.bits)
                resolved := confirmed
                // Only the held decode slot and an accepted response can be younger than EX. Rebuild on every
                // lookup so a stall never shifts twice and a redirect keeps the actual resolving outcome.
                val held = RegInit(false.B)
                val taken = Reg(Bool())
                val prediction = revised.fold[Referable[Bool]](predictedTaken)(_._3)
                when(issued | io.redirect.valid) { held := false.B }
                when(io.out.fire) {
                    held := branch
                    taken := prediction
                }
                val keep = held & !io.redirect.valid
                val accept = io.out.fire & branch
                if config.policy.staged then
                    // Rebuild at the tagged read. Registering the two enables keeps decode ready off the wide shift.
                    val decoded = append(resolved, regNext(keep, false.B), regNext(taken))
                    bpu.io.speculative_history.get := append(decoded, regNext(accept, false.B), taken)
                else bpu.io.speculative_history.get := append(append(confirmed, keep, taken), accept, prediction)
            }
            val depth = config.policy.snapshots
            val size = config.strategy.evidenceBits
            val pointer = log2Ceil(depth)
            val snapshots = Reg(Vec(depth, UInt(size + late.size + fastTaken.size + disagreement.size)))
            val head = RegInit(0.U(pointer))
            val tail = RegInit(0.U(pointer))
            val full = RegInit(false.B)
            val nextTail = addWrap(tail, 1.U(pointer), pointer)
            // A buffered request and a one-cycle memory occupy two slots at full throughput. Only deeper
            // staged queues can remove decode ready from the PC path without a bubble every third cycle.
            space := (if config.policy.staged && depth > 2 then !full else !full | io.out.fire)
            val snapshot = late match
                case None =>
                    when(io.ibus.req.fire) { snapshots.ref(tail) := bpu.io.evidence.get }
                    snapshots.ref(head)
                case Some(direction) =>
                    // A one-cycle response arrives with its tagged result. Slower responses read the reserved
                    // slot. A restart must also cancel the previous epoch's deferred write.
                    val arriving = regNext(io.ibus.req.fire & !restart, false.B)
                    val slot = regNext(tail)
                    val tagged = (bpu.io.late_taken.get.asBits ## bpu.io.evidence.get.asBits).asUInt
                    val result = fastTaken.fold[Referable[UInt]](tagged) { _ =>
                        val predicted = regNext(bpu.io.pred_next_pc) =/= regNext(fallThrough)
                        val saved = predicted.asBits ## tagged.asBits
                        if disagreement.nonEmpty then ((predicted ^ bpu.io.late_taken.get).asBits ## saved).asUInt
                        else saved.asUInt
                    }
                    when(arriving) { snapshots.ref(slot) := result }
                    val selected = Node(((arriving & (slot === head)) ? (result, snapshots.ref(head))).asBits)
                    direction := selected.bit(size)
                    fastTaken.foreach(_ := selected.bit(size + 1))
                    disagreement.foreach(_ := selected.bit(size + 2))
                    selected.bits(size - 1, 0).asUInt
            when(io.ibus.req.fire) {
                tail := nextTail
                full := io.out.fire ? (full, nextTail === head)
            }
            // Stale responses do not consume a snapshot in the new epoch.
            val decoded = Reg(UInt(size))
            when(io.out.fire) {
                decoded := snapshot
                head := addWrap(head, 1.U(pointer), pointer)
                when(!io.ibus.req.fire) { full := false.B }
            }
            when(restart) {
                head := 0.U(pointer)
                tail := 0.U(pointer)
                full := false.B
            }
            // A redirect cancels younger fetches. The resolving instruction still trains one cycle after EX.
            val executing = Reg(UInt(size))
            when(issued) { executing := decoded }
            bpu.io.training.get := regNext(executing)
        }
        when(restart) {
            epoch := (epoch.asBits.asUInt + 1.U(IbusUser.epochBits)).asBits.bits(IbusUser.epochBits - 1, 0).asUInt
        }

        io.out.bits.pc := respPc
        io.out.bits.inst := inst
        io.out.bits.fall_through := fall
        io.out.bits.pht_count := IbusUser.phtCountOf(io.ibus.resp.bits.user, width)
