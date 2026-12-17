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
import nzea_core.front.FrontPolicy
import nzea_core.front.idu.RvcExpand
import nzea_core.front.ifu.bp.{Bpu, BpuParameter, JumpPredecode}
import nzea_core.isa.Isa
import nzea_rtl.bus.LiteBusRO
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

/** One fetch result: the pc the word was read from, the word itself, the pc the fetch stream goes on with — the
  * prediction, not the fall-through — the instruction's own fall-through, and the direction counter the prediction
  * read.
  */
class FetchedInst(width: Int, hasC: Boolean) extends Bundle:
    val pc = Aligned(UInt(width))
    val inst = Aligned(UInt(32))
    val next_pc = Aligned(UInt(width))
    val is_rvc = Option.when(hasC)(Aligned(Bool()))
    val pht_count = Aligned(UInt(BpUpdate.phtCountBits))

case class IfuParameter(isa: Isa, defaultPc: Long, bpu: Option[BpuConfig], front: FrontPolicy) extends Parameter:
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

    val out = Aligned(Decoupled(new FetchedInst(parameter.config.width, parameter.config.isa.hasC)))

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
        val lanes = width / 8
        val offsetWidth = log2Ceil(lanes)

        if parameter.config.isa.hasC then
            val fetchPc = RegInit(pcReset.U(width))
            val epoch = RegInit(0.U(IbusUser.epochBits))
            val fetchPcBits: Node[Bits] = Node(fetchPc.asBits)
            val wordAddr: Node[UInt] = (fetchPcBits.bits(width - 1, offsetWidth) ## 0.B(offsetWidth)).asUInt
            val alignedNext = constAdder((fetchPcBits.bits(width - 1, 2) ## 0.B(2)).asUInt, 4, width)

            val metaDepth = 4
            val metaPtrW = log2Ceil(metaDepth)
            val metaPc = Reg(Vec(metaDepth, UInt(width)))
            val metaHead = RegInit(0.U(metaPtrW))
            val metaTail = RegInit(0.U(metaPtrW))
            val metaFull = RegInit(false.B)
            val nextMetaTail = addWrap(metaTail, 1.U(metaPtrW), metaPtrW)

            val hwDepth = 8
            val hwPtrW = log2Ceil(hwDepth)
            val hwCntW = log2Ceil(hwDepth + 1)
            val hwData = Reg(Vec(hwDepth, UInt(16)))
            val hwPc = Reg(Vec(hwDepth, UInt(width)))
            val hwHead = RegInit(0.U(hwPtrW))
            val hwTail = RegInit(0.U(hwPtrW))
            val hwCount = RegInit(0.U(hwCntW))

            io.ibus.req.valid := !io.redirect.valid & !metaFull
            io.ibus.req.bits.addr := wordAddr
            io.ibus.req.bits.user := IbusUser.pack(epoch)
            io.ibus.req.bits.id := 0.U(Ifu.busIdWidth)

            io.ibus.resp.ready := (hwCount <= (hwDepth - 2).U(hwCntW)) | io.redirect.valid

            val respPc: Node[UInt] = Node(metaPc.ref(metaHead))
            val respPcBits: Node[Bits] = Node(respPc.asBits)
            val respOffset: Node[UInt] = respPcBits.bits(offsetWidth - 1, 0).asUInt
            val rdata: Node[Bits] = Node(io.ibus.resp.bits.data.asBits)
            val word32: Node[Bits] =
                Node(muxTree(respOffset, (0 until lanes).map(i => rdata.bits((i & ~3) * 8 + 31, (i & ~3) * 8))))
            val hwLow: Node[UInt] = word32.bits(15, 0).asUInt
            val hwHigh: Node[UInt] = word32.bits(31, 16).asUInt
            val skipLow: Node[Bool] = respPcBits.bit(1)
            val respPcPlus2 = constAdder(respPc, 2, width)

            val current = IbusUser.epochOf(io.ibus.resp.bits.user, width) === epoch
            val doPush = io.ibus.resp.fire & current & !io.redirect.valid

            val hwHeadPlus1 = addWrap(hwHead, 1.U(hwPtrW), hwPtrW)
            val hwTailPlus1 = addWrap(hwTail, 1.U(hwPtrW), hwPtrW)
            val hw0 = hwData.ref(hwHead)
            val hw1 = hwData.ref(hwHeadPlus1)
            val pc0 = hwPc.ref(hwHead)
            val isRvc = Node(hw0.asBits).bits(1, 0).asUInt =/= 3.U(2)
            val canEmit = ((hwCount >= 1.U(hwCntW)) & isRvc) | ((hwCount >= 2.U(hwCntW)) & !isRvc)

            val expanded = RvcExpand.expand(hw0, parameter.config.isa)
            val full32 = (hw1.asBits ## hw0.asBits).asUInt
            val pcPlus2 = constAdder(pc0, 2, width)
            val pcPlus4 = constAdder(pc0, 4, width)
            val fallOut = isRvc ? (pcPlus2, pcPlus4)

            io.out.valid := canEmit & !io.redirect.valid
            io.out.bits.pc := pc0
            io.out.bits.inst := isRvc ? (expanded, full32)
            io.out.bits.is_rvc.foreach(_ := isRvc)
            io.out.bits.next_pc := fallOut
            io.out.bits.pht_count := 0.U(BpUpdate.phtCountBits)

            val pushAmt: Referable[UInt] = doPush ? (skipLow ? (1.U(hwCntW), 2.U(hwCntW)), 0.U(hwCntW))
            val popAmt: Referable[UInt] = io.out.fire ? (isRvc ? (1.U(hwCntW), 2.U(hwCntW)), 0.U(hwCntW))

            when(io.redirect.valid) {
                fetchPc := io.redirect.next_pc
                epoch := (epoch.asBits.asUInt + 1.U(IbusUser.epochBits)).asBits.bits(IbusUser.epochBits - 1, 0).asUInt
                metaHead := 0.U(metaPtrW)
                metaTail := 0.U(metaPtrW)
                metaFull := false.B
                hwHead := 0.U(hwPtrW)
                hwTail := 0.U(hwPtrW)
                hwCount := 0.U(hwCntW)
            }.otherwise {
                when(io.ibus.req.fire) {
                    fetchPc := alignedNext
                    metaPc.ref(metaTail) := fetchPc
                    metaTail := nextMetaTail
                    metaFull := doPush ? (metaFull, nextMetaTail === metaHead)
                }
                when(doPush) {
                    metaHead := addWrap(metaHead, 1.U(metaPtrW), metaPtrW)
                    when(!io.ibus.req.fire) { metaFull := false.B }
                    hwData.ref(hwTail) := skipLow ? (hwHigh, hwLow)
                    hwPc.ref(hwTail) := respPc
                    when(!skipLow) {
                        hwData.ref(hwTailPlus1) := hwHigh
                        hwPc.ref(hwTailPlus1) := respPcPlus2
                    }
                }
                hwTail := addWrap(hwTail, Node(pushAmt.asBits).bits(hwPtrW - 1, 0).asUInt, hwPtrW)
                hwHead := addWrap(hwHead, Node(popAmt.asBits).bits(hwPtrW - 1, 0).asUInt, hwPtrW)
                hwCount := subWrap(addWrap(hwCount, pushAmt, hwCntW), popAmt, hwCntW)
            }
        else
            val pc = RegInit(pcReset.U(width))
            // Increment the current PC in parallel with branch resolution, not the late redirect mux output.
            val fallThrough = constAdder(pc, 4, width)
            val epoch = RegInit(0.U(IbusUser.epochBits))

            val metaDepth = 4
            val metaPtrW = log2Ceil(metaDepth)
            val metaPc = Reg(Vec(metaDepth, UInt(width)))
            val metaNextPc = Option.when(parameter.bpu.isDefined)(Reg(Vec(metaDepth, UInt(width))))
            val metaPht = Option.when(parameter.bpu.isDefined)(Reg(Vec(metaDepth, UInt(BpUpdate.phtCountBits))))
            val metaHead = RegInit(0.U(metaPtrW))
            val metaTail = RegInit(0.U(metaPtrW))
            val metaFull = RegInit(false.B)
            val nextMetaTail = addWrap(metaTail, 1.U(metaPtrW), metaPtrW)

            // With no predictor the prediction is the fall-through alone, so the config only decides what the answer is
            // worth.
            val bpu = Bpu.instantiate(BpuParameter(parameter.config.isa, parameter.config.defaultPc, parameter.bpu))

            val pcBits: Node[Bits] = Node(pc.asBits)
            val wordAddr: Node[UInt] = (pcBits.bits(width - 1, offsetWidth) ## 0.B(offsetWidth)).asUInt
            val respPc: Node[UInt] = Node(metaPc.ref(metaHead))
            val fall: Node[UInt] = constAdder(respPc, 4, width)
            val respNextPc: Node[UInt] = metaNextPc.fold[Node[UInt]](fall)(m => Node(m.ref(metaHead)))
            val respPht: Node[UInt] =
                metaPht.fold[Node[UInt]](Node(0.U(BpUpdate.phtCountBits)))(m => Node(m.ref(metaHead)))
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
            io.ibus.req.bits.user := IbusUser.pack(epoch)
            io.ibus.req.bits.id := 0.U(Ifu.busIdWidth)

            // `out.ready` is the only condition on accepting a response: a fetch from a killed stream is consumed and digested
            // (out.valid stays low) instead of being refused, so no request is left dangling on the bus.
            io.ibus.resp.ready := io.out.ready
            val current = IbusUser.epochOf(io.ibus.resp.bits.user, width) === epoch
            // A correction consumes its instruction. Suppress the younger response until the epoch changes.
            val available = io.ibus.resp.valid & current & !io.redirect.valid
            io.out.valid := predecodeRedirect.fold[Referable[Bool]](available)(r => available & !r)
            val fastTaken = Option.when(earlyRestart && late.nonEmpty)(Wire(Bool()))
            val disagreement = Option.when(earlyRestart && late.nonEmpty && bpu.io.advance.nonEmpty)(Wire(Bool()))
            val predictedTaken = fastTaken.fold[Referable[Bool]](respNextPc =/= fall)(identity)
            val revised = late.map { taken =>
                val bits = Node(inst.asBits)
                val offset =
                    (fill(width - 12, bits.bit(31)) ## bits.bit(7).asBits ## bits.bits(30, 25) ## bits.bits(11, 8) ## 0
                        .B(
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
            val snapSpace = Wire(Bool())
            if io.issued.isEmpty then snapSpace := true.B
            val space = !metaFull & snapSpace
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
            when(io.ibus.req.fire) {
                metaPc.ref(metaTail) := pc
                metaNextPc.foreach(_.ref(metaTail) := bpu.io.pred_next_pc)
                metaPht.foreach(_.ref(metaTail) := bpu.io.pred_count)
                metaTail := nextMetaTail
                metaFull := io.out.fire ? (metaFull, nextMetaTail === metaHead)
            }
            when(io.out.fire) {
                metaHead := addWrap(metaHead, 1.U(metaPtrW), metaPtrW)
                when(!io.ibus.req.fire) { metaFull := false.B }
            }
            when(restart) {
                metaHead := 0.U(metaPtrW)
                metaTail := 0.U(metaPtrW)
                metaFull := false.B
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
                    val prediction = revised.fold[Referable[Bool]](predictedTaken)(_._3)
                    val accept = io.out.fire & branch
                    if parameter.front.decoupled then
                        val specHist = RegInit(0.U(h))
                        val nextSpec = io.redirect.valid ? (confirmed, append(specHist, accept, prediction))
                        specHist := nextSpec
                        bpu.io.speculative_history.get := (if config.policy.staged then specHist else nextSpec)
                    else
                        // Only the held decode slot and an accepted response can be younger than EX. Rebuild on every
                        // lookup so a stall never shifts twice and a redirect keeps the actual resolving outcome.
                        val held = RegInit(false.B)
                        val taken = Reg(Bool())
                        when(issued | io.redirect.valid) { held := false.B }
                        when(io.out.fire) {
                            held := branch
                            taken := prediction
                        }
                        val keep = held & !io.redirect.valid
                        if config.policy.staged then
                            // Rebuild at the tagged read. Registering the two enables keeps decode ready off the wide shift.
                            val decoded = append(resolved, regNext(keep, false.B), regNext(taken))
                            bpu.io.speculative_history.get := append(decoded, regNext(accept, false.B), taken)
                        else
                            bpu.io.speculative_history.get := append(append(confirmed, keep, taken), accept, prediction)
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
                snapSpace := (if config.policy.staged && depth > 2 then !full else !full | io.out.fire)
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
                // A redirect cancels younger fetches. The resolving instruction still trains one cycle after EX.
                val executing = Reg(UInt(size))
                if parameter.front.decoupled then
                    val decDepth = 1 << log2Ceil(parameter.front.ibufDepth + 2)
                    val decPtrW = log2Ceil(decDepth)
                    val decFifo = Reg(Vec(decDepth, UInt(size)))
                    val decHead = RegInit(0.U(decPtrW))
                    val decTail = RegInit(0.U(decPtrW))
                    when(io.out.fire) {
                        decFifo.ref(decTail) := snapshot
                        decTail := addWrap(decTail, 1.U(decPtrW), decPtrW)
                        head := addWrap(head, 1.U(pointer), pointer)
                        when(!io.ibus.req.fire) { full := false.B }
                    }
                    when(issued) {
                        executing := decFifo.ref(decHead)
                        decHead := addWrap(decHead, 1.U(decPtrW), decPtrW)
                    }
                    when(io.redirect.valid) {
                        decHead := 0.U(decPtrW)
                        decTail := 0.U(decPtrW)
                    }
                else
                    // Stale responses do not consume a snapshot in the new epoch.
                    val decoded = Reg(UInt(size))
                    when(io.out.fire) {
                        decoded := snapshot
                        head := addWrap(head, 1.U(pointer), pointer)
                        when(!io.ibus.req.fire) { full := false.B }
                    }
                    when(issued) { executing := decoded }
                when(restart) {
                    head := 0.U(pointer)
                    tail := 0.U(pointer)
                    full := false.B
                }
                bpu.io.training.get := regNext(executing)
            }
            when(restart) {
                epoch := (epoch.asBits.asUInt + 1.U(IbusUser.epochBits)).asBits.bits(IbusUser.epochBits - 1, 0).asUInt
            }

            io.out.bits.pc := respPc
            io.out.bits.inst := inst
            io.out.bits.pht_count := respPht
