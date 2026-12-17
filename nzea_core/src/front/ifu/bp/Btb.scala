package nzea_core.front.ifu.bp

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.{CoreConfig, TargetPolicy}
import nzea_core.isa.Isa
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class BtbParameter(
    isa: Isa,
    defaultPc: Long,
    entries: Int,
    withRas: Boolean,
    useRegs: Boolean,
    protection: Int,
    returnEntries: Int,
    targets: String,
    hash: Boolean,
    ways: Int,
    pipedFill: Boolean,
    earlyRestart: Boolean,
    ahead: Boolean,
    compactTarget: Boolean
) extends Parameter:
    val policy = TargetPolicy.valueOf(targets)
    val indexBits = log2Ceil(entries / ways)
    require(!compactTarget || policy == TargetPolicy.Conditional)
    val config: CoreConfig = CoreConfig(isa, defaultPc)
    require(!pipedFill || ways > 1)
    require(ways >= 1 && (ways & (ways - 1)) == 0 && entries / ways >= 2)
    require(protection >= 0 && (ways == 1 || protection == 0))
    require(returnEntries == 0 || (withRas && returnEntries >= 2 && (returnEntries & (returnEntries - 1)) == 0))
    require(entries >= 2 && (entries & (entries - 1)) == 0, s"btb entries must be a power of two >= 2, got $entries")

given upickle.default.ReadWriter[BtbParameter] = upickle.default.macroRW

class BtbLayers(parameter: BtbParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class BtbIO(parameter: BtbParameter) extends HWBundle(parameter):
    private val width = parameter.config.width
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())

    /** The pc being predicted: the read is issued with it, and the answer is out a cycle later. */
    val lookup_pc = Flipped(UInt(width))
    val ahead_index = Option.when(parameter.ahead)(Flipped(UInt(parameter.indexBits)))
    val pred_index = Option.when(parameter.ahead)(Aligned(UInt(parameter.indexBits)))
    val pred_hit = Aligned(Bool())
    val pred_target = Aligned(UInt(width))
    val pred_jump = Option.when(parameter.policy == TargetPolicy.Split)(Aligned(Bool()))
    val update_jump = Option.when(parameter.policy != TargetPolicy.Shared)(Flipped(Bool()))
    val pred_pop = Option.when(parameter.withRas)(Aligned(Bool()))

    val update_valid = Flipped(Bool())
    val update_pc = Flipped(UInt(width))
    val update_target = Flipped(UInt(width))
    val update_pop = Option.when(parameter.withRas)(Flipped(Bool()))

class BtbProbe(parameter: BtbParameter) extends DVBundle[BtbParameter, BtbLayers](parameter)

object BtbIndex:

    def apply(
        parameter: BtbParameter,
        pc: Referable[UInt]
    )(using Arena, Context, Block, TypeImpl, sourcecode.File, sourcecode.Line, InstanceContext): Node[UInt] =
        val n = parameter.indexBits
        val bits = Node(pc.asBits)
        val low = bits.bits(n + 1, 2)
        if parameter.hash then
            require(2 * n + 2 <= parameter.config.width)
            (low ^ bits.bits(2 * n + 1, n + 2)).asUInt
        else low.asUInt

/** Target buffer: a pc-indexed slot per entry, each holding `{tag, target}` — where a taken transfer goes.
  *
  * The buffer is written by taken resolutions only, and a lookup hits only when the slot's tag names the pc being
  * predicted: an entry only ever holds a pc that resolved taken, and `index ## tag` is the entry's whole pc, so a pc
  * whose instruction is not a taken branch cannot hit — a non-branch fetch is never steered anywhere. Aliasing between
  * branches costs a displacement, never a false hit.
  */
@generator
object Btb extends Generator[BtbParameter, BtbLayers, BtbIO, BtbProbe]:
    override def moduleName(parameter: BtbParameter): String = "Btb"

    def architecture(parameter: BtbParameter) =
        val io = summon[Interface[BtbIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val width = parameter.config.width
        val ways = parameter.ways
        val entries = parameter.entries / ways
        val indexBits = parameter.indexBits
        val tagBits = width - indexBits - 2
        val targetBits = if parameter.compactTarget then 12 else width - 2
        // XOR is reversible while both index fields fit in the offset. Store the next set in place of the low bits.
        val storeIndex = parameter.compactTarget && parameter.ahead && parameter.hash && 2 * indexBits <= 11

        def indexOf(pc: Referable[UInt]): Node[UInt] = BtbIndex(parameter, pc)
        def tagOf(pc: Referable[UInt]): Node[UInt] = Node(pc.asBits).bits(width - 1, indexBits + 2).asUInt

        // The pc the outstanding read was issued with. It resets to the reset pc so the first cycle's valid read —
        // and with it the first hit — is answered from the reset valids rather than from an undefined index.
        val readPc = RegInit((BigInt(parameter.config.defaultPc) & ((BigInt(1) << width) - 1)).U(width))
        val readIndex: Referable[UInt] = io.ahead_index.getOrElse(indexOf(io.lookup_pc))
        val selectedIndex = if parameter.ahead then regNext(readIndex) else indexOf(readPc)
        val rightSet = if parameter.ahead then selectedIndex === indexOf(readPc) else true.B
        val rowSelect = Option.when(parameter.ahead && ways > 1 && !parameter.useRegs) {
            val rows = (0 until entries).reverse.map(i => dontTouch(readIndex === i.U(indexBits)))
            rows.map(x => Node(x.asBits)).reduce((a, b) => Node(a ## b)).asUInt
        }

        val valids = Seq.fill(ways)(Reg(Vec(entries, Bool())))
        when(!io.resetN.asBool) {
            for valid <- valids; index <- 0 until entries do valid(index) := false.B
        }

        val separateReturns = parameter.returnEntries > 0
        val storedPop = io.update_pop.filterNot(_ => separateReturns)
        val entryBits = (if ways == 1 then tagBits else 0) + targetBits + storedPop.size + io.pred_jump.size
        val trainTarget =
            if parameter.policy == TargetPolicy.Conditional then io.update_valid & !io.update_jump.get
            else io.update_valid

        // The written values are named outside the guards: a value's definition belongs to the block that creates it,
        // and only the connects sit inside the `when`.
        def stage[T <: Data & Connectable](value: Referable[T]): Referable[T] =
            if parameter.pipedFill then regNext(value) else value
        val incoming = indexOf(io.update_pc)
        val incomingTag = tagOf(io.update_pc)
        val write = stage(incoming)
        val updateTag = stage(incomingTag)
        val updateTarget = if parameter.compactTarget then
            // A B-immediate spans at most half an 8 KiB region. PC bit 12 gives the direction of a crossing.
            val pc = Node(io.update_pc.asBits)
            val target = Node(io.update_target.asBits)
            val crossing = pc.bit(13) ^ target.bit(13)
            val offset =
                if storeIndex then target.bits(12, indexBits + 2) ## indexOf(io.update_target).asBits
                else target.bits(12, 2)
            (crossing.asBits ## offset).asUInt
        else Node(io.update_target.asBits).bits(targetBits + 1, 2).asUInt
        def admit(): Node[Bool] =
            // A short tag alias can only admit a replacement. Fetch still checks the full tag in RAM.
            val offsetBits = math.max(10, indexBits + 1)
            val budgetBits = BigInt(parameter.protection).bitLength
            val offset = Node(io.update_pc.asBits).bits(offsetBits + 1, 2).asUInt
            val signature = Node(offset.asBits).bits(offsetBits - 1, indexBits).asUInt
            val previous = Reg(UInt(offsetBits))
            val resident = Reg(Vec(entries, UInt(offsetBits - indexBits)))
            val budget = Reg(Vec(entries, UInt(budgetBits)))
            val remaining = budget.ref(write)
            val refresh = resident.ref(write) === signature
            val occupied = valids.head.ref(write)
            val repeated = previous === offset
            val accept = !occupied | refresh | repeated | (remaining === 0.U(budgetBits))
            val reload = occupied ? (parameter.protection.U(budgetBits), 0.U(budgetBits))
            when(trainTarget) {
                previous := offset
                when(accept) { resident.ref(write) := signature }
                budget.ref(write) := accept ? (reload, subWrap(remaining, 1.U(budgetBits), budgetBits))
            }
            Node(trainTarget & accept)

        val tags = Option.when(ways > 1)(Seq.fill(ways)(Reg(Vec(entries, UInt(tagBits)))))
        val enables = tags match
            case None => Seq(if parameter.protection > 0 then admit() else trainTarget)
            case Some(directory) =>
                val wayBits = log2Ceil(ways)
                val victim = Reg(Vec(entries, UInt(wayBits)))
                val selected = victim.ref(write)
                val commit: Referable[Bool] = if parameter.pipedFill then regNext(trainTarget, false.B) else trainTarget
                val sameSet = incoming === write
                val sameTag = incomingTag === updateTag
                val writes = directory.indices.map(_ => Wire(Bool()))
                val matches = directory.indices.map { i =>
                    val hit = valids(i).ref(incoming) & (directory(i).ref(incoming) === incomingTag)
                    // The directory still holds the victim on a back-to-back replacement. Forward hits and evictions.
                    if parameter.pipedFill then regNext((sameSet & writes(i)) ? (sameTag, hit), false.B)
                    else hit
                }
                val replace = !matches.reduce(_ | _)
                when(commit & replace) { victim.ref(write) := addWrap(selected, 1.U(wayBits), wayBits) }
                when(!io.resetN.asBool) {
                    for index <- 0 until entries do victim(index) := 0.U(wayBits)
                }
                matches.indices.foreach { i =>
                    writes(i) := commit & (matches(i) | (replace & (selected === i.U(wayBits))))
                    when(writes(i)) { directory(i).ref(write) := updateTag }
                }
                writes
        val payload = if ways == 1 then updateTag.asBits ## updateTarget.asBits else updateTarget.asBits
        val taggedTarget = storedPop.map(pop => (pop.asBits ## payload).asUInt).getOrElse(payload.asUInt)
        val data = stage(
            if parameter.policy == TargetPolicy.Split then (io.update_jump.get.asBits ## taggedTarget.asBits).asUInt
            else taggedTarget
        )
        readPc := io.lookup_pc

        /** The stored tag against the outstanding read's, in four-bit groups under a kept tree.
          *
          * The compare is the fetch loop's longest single cone — the loop is one cycle by construction, so its depth is
          * the whole budget — and a mapper left to itself reads a wide equality as one function and folds it into a
          * weak two-input chain. The groups are the equality's own depth written down, and `dontTouch` keeps the
          * mapping from re-reading them whole.
          */
        def tagMatch(stored: Node[UInt], lookup: Node[UInt]): Node[Bool] =
            val storedBits: Node[Bits] = Node(stored.asBits)
            val lookupBits: Node[Bits] = Node(lookup.asBits)
            def group(lo: Int): Node[Bool] =
                val hi = math.min(lo + 3, tagBits - 1)
                dontTouch(storedBits.bits(hi, lo).asUInt === lookupBits.bits(hi, lo).asUInt)
            def tree(parts: Seq[Node[Bool]]): Node[Bool] =
                if parts.sizeIs == 1 then parts.head
                else
                    tree(
                        parts
                            .grouped(2)
                            .map(pair => dontTouch(if pair.sizeIs == 1 then pair.head else pair(0) & pair(1)))
                            .toSeq
                    )
            tree((0 until (tagBits + 3) / 4).map(i => group(i * 4)).toSeq)

        def returnHit(pop: Referable[Bool]): Node[Bool] =
            // A hot branch can keep a return out of the small BTB indefinitely. Train its tag even on rejected fills.
            val entries = parameter.returnEntries
            val indexBits = log2Ceil(entries)
            val tagBits = width - indexBits - 2
            def tagOf(pc: Referable[UInt]): Node[UInt] = Node(pc.asBits).bits(width - 1, indexBits + 2).asUInt
            val tags = Reg(Vec(entries, UInt(tagBits)))
            val valid = Reg(Vec(entries, Bool()))
            def slot(pc: Referable[UInt]): Node[UInt] =
                val bits = Node(pc.asBits)
                val shift = math.max(12, indexBits + 2)
                val index = bits.bits(indexBits + 1, 2)
                if shift + indexBits <= width then (index ^ bits.bits(shift + indexBits - 1, shift)).asUInt
                else index.asUInt
            // Delay the write alongside readPc so a simultaneous lookup sees the old tag.
            val train = RegInit(false.B)
            val address = Reg(UInt(indexBits))
            val data = Reg(UInt(tagBits))
            train := io.update_valid & pop
            address := slot(io.update_pc)
            data := tagOf(io.update_pc)
            when(train) {
                tags.ref(address) := data
                valid.ref(address) := true.B
            }
            when(!io.resetN.asBool) {
                for index <- 0 until entries do valid(index) := false.B
            }
            val hits = (0 until entries).map { i =>
                valid(i) & (tags(i) === tagOf(readPc))
            }
            muxTree(slot(readPc), hits)

        val banks = enables.indices.map { i =>
            val enable = enables(i)
            val valid = valids(i)
            when(enable & io.resetN.asBool) { valid.ref(write) := true.B }
            // Early restart cannot drive the tag mux before the clock edge. Compare all sets after it
            // and recover the pre-write tag on a collision to match the read-first payload.
            val delayed = parameter.useRegs && parameter.earlyRestart
            val readValid = if delayed then
                val previous = Reg(Vec(entries, Bool()))
                for j <- 0 until entries do previous(j) := valid(j) & io.resetN.asBool
                previous.ref(selectedIndex)
            else regNext(valid.ref(readIndex), false.B)
            val entry: Node[Bits] = if parameter.useRegs then
                val rows = Reg(Vec(entries, UInt(entryBits)))
                val pending = RegInit(false.B)
                val address = Reg(UInt(indexBits))
                val payloadReg = Reg(UInt(entryBits))
                pending := enable
                address := write
                payloadReg := data
                when(pending) { rows.ref(address) := payloadReg }
                Node(rows.ref(selectedIndex).asBits)
            else
                val table = SyncRam.instantiate(
                    SyncRamParameter(entryBits, entries, SyncRamPorts.OneR1W, SyncRamReadUnderWrite.ReadFirst)
                )
                table.io.clock := io.clock
                table.io.rEn := true.B
                table.io.rAddr := readIndex
                table.io.wEn := enable
                table.io.wAddr := write
                table.io.wData := data
                Node(table.io.rData.asBits)
            val lookupTag = tagOf(readPc)
            val matched = tags match
                case Some(directory) if delayed =>
                    val previous = regNext(directory(i).ref(write))
                    val hits = (0 until entries).map { j =>
                        val replaced = regNext(enable & (write === j.U(indexBits)), false.B)
                        replaced ? (previous === lookupTag, directory(i)(j) === lookupTag)
                    }
                    muxTree(selectedIndex, hits)
                case _ =>
                    val storedTag = tags match
                        case Some(directory) =>
                            val row = rowSelect.fold[Referable[UInt]](directory(i).ref(readIndex)) { select =>
                                mux1H(select, (0 until entries).map(j => directory(i)(j)), tagBits)
                            }
                            Node(regNext(row))
                        case None => entry.bits(tagBits + targetBits - 1, targetBits).asUInt
                    tagMatch(storedTag, lookupTag)
            (readValid & rightSet & matched, entry)
        }
        val hit = banks.map(_._1).reduce(_ | _)
        val select = banks.reverse.map(bank => Node(bank._1.asBits)).reduce((a, b) => Node(a ## b)).asUInt
        val entry = if ways == 1 then banks.head._2 else mux1H(select, banks.map(_._2), entryBits)
        val storedTarget = if parameter.compactTarget then
            val pageBits = width - 13
            val bits = Node(readPc.asBits)
            val page = bits.bits(width - 1, 13).asUInt
            val next = constAdder(page, 1, pageBits)
            val inverted = (~Node(page.asBits)).asUInt
            val prev = (~Node(constAdder(inverted, 1, pageBits).asBits)).asUInt
            val adjacent = dontTouch(bits.bit(12) ? (next, prev))
            val high = entry.bit(11) ? (adjacent, page)
            val offset = if storeIndex then
                val low = entry.bits(indexBits - 1, 0) ^ entry.bits(2 * indexBits - 1, indexBits)
                entry.bits(10, indexBits) ## low
            else entry.bits(10, 0)
            (high.asBits ## offset ## 0.B(2)).asUInt
        else (entry.bits(targetBits - 1, 0) ## 0.B(2)).asUInt
        io.pred_jump.foreach(_ := entry.bit(entryBits - 1))
        io.pred_hit := hit
        io.pred_target := storedTarget
        io.pred_index.foreach { port =>
            val used = if parameter.hash then 2 * indexBits else indexBits
            if storeIndex then port := entry.bits(indexBits - 1, 0).asUInt
            else if ways > 1 && parameter.hash && !parameter.compactTarget then
                val indices = banks.map { (_, row) =>
                    val target = (row.bits(used - 1, 0) ## 0.B(2)).asUInt
                    dontTouch(indexOf(target))
                }
                port := mux1H(select, indices, indexBits)
            else port := indexOf(storedTarget)
        }
        io.pred_pop.zip(io.update_pop).foreach { (pred, pop) =>
            pred := (if separateReturns then returnHit(pop) else hit & entry.bit(entryBits - 1 - io.pred_jump.size))
        }
