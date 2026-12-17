package nzea_core.front.ifu.bp

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.BpuStrategy
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

object Direction:

    private def fold(value: Referable[UInt], length: Int, bits: Int)(using
        Arena,
        Context,
        Block,
        sourcecode.File,
        sourcecode.Line,
        InstanceContext
    ): Node[Bits] =
        val data = Node(value.asBits)
        (0 until length by bits)
            .map { lo =>
                val n = math.min(length - lo, bits)
                val part = data.bits(lo + n - 1, lo)
                if n == bits then Node(part) else Node(0.B(bits - n) ## part)
            }
            .reduce((a, b) => Node(a ^ b))

    def index(pc: Referable[UInt], history: Referable[UInt], length: Int, bits: Int)(using
        Arena,
        Context,
        Block,
        sourcecode.File,
        sourcecode.Line,
        InstanceContext
    ): Node[UInt] = (Node(pc.asBits).bits(bits + 1, 2) ^ fold(history, length, bits)).asUInt

    def tage(
        config: BpuStrategy.Tage,
        pipelined: Boolean,
        width: Int,
        resetN: Referable[Bool],
        lookup: Referable[UInt],
        history: Referable[UInt],
        base: Referable[Bool],
        resolve: Referable[Bool],
        pc: Referable[UInt],
        outcome: Referable[Bool],
        count: Referable[UInt],
        training: Referable[UInt]
    )(using
        ClockScope,
        ResetScope,
        Arena,
        Context,
        Block,
        TypeImpl,
        sourcecode.File,
        sourcecode.Line,
        InstanceContext
    ): (Referable[Bool], Referable[UInt]) =
        val h = config.historyBits
        val c = config.counterBits
        val u = config.usefulBits
        def stage[T <: Data & Connectable](value: Referable[T]): Referable[T] =
            if pipelined then regNext(value) else value
        val train: Referable[Bool] = if pipelined then regNext(resolve, false.B) else resolve
        val taken = stage(outcome)
        val saved = Node(training.asBits)
        val savedHistory = saved.bits(h - 1, 0).asUInt
        val banks = config.tables.indices
        val hits = banks.map(i => stage(saved.bit(h + 2 * i)))
        val predictions = banks.map(i => stage(saved.bit(h + 2 * i + 1)))
        val baseTaken = stage(Node(count.asBits).bit(1))
        def prior(end: Int): Referable[Bool] =
            muxCase(baseTaken, (0 until end).reverse.map(i => (hits(i), predictions(i))))
        val wrong = prior(banks.size) ^ taken
        def adjust(value: Referable[UInt], up: Referable[Bool], bits: Int): Referable[UInt] =
            val max = ((1 << bits) - 1).U(bits)
            val higher = (value === max) ? (value, addWrap(value, 1.U(bits), bits))
            val lower = (value === 0.U(bits)) ? (value, subWrap(value, 1.U(bits), bits))
            up ? (higher, lower)

        val results = banks.map { i =>
            val bank = config.tables(i)
            val n = log2Ceil(bank.entries)
            val t = bank.tag
            def tag(address: Referable[UInt], past: Referable[UInt]): Node[UInt] =
                val key = fold(Node(address.asBits).bits(width - 1, 2).asUInt, width - 2, t)
                val mix = fold(past, bank.history, t)
                val rotate = mix.bits(t - 2, 0) ## mix.bit(t - 1).asBits
                (key ^ rotate).asUInt
            val read = index(lookup, history, bank.history, n)
            val address = index(pc, savedHistory, bank.history, n)
            val write = stage(address)
            val valid = Reg(Vec(bank.entries, Bool()))
            val rows = Reg(Vec(bank.entries, UInt(t + c + u)))
            val pending = Wire(Bool())
            val payload = Wire(UInt(t + c + u))
            // Keep the write fanout off allocation. Both read ports must see the deferred write.
            val commit = if pipelined then regNext(pending, false.B) else pending
            val destination = stage(write)
            val data = stage(payload)
            def readRow(slot: Referable[UInt]) =
                val value = rows.ref(slot)
                val live = valid.ref(slot)
                if pipelined then
                    val forward = commit & (slot === destination)
                    (forward ? (data, value), forward | live)
                else (value, live)
            val (predictionRow, validRow) = readRow(read)
            val row = Node(regNext(predictionRow).asBits)
            val hit = regNext(validRow, false.B) & (row.bits(t + c + u - 1, c + u).asUInt === regNext(
                tag(lookup, history)
            ))
            val prediction = row.bit(c + u - 1)
            val (raw, live) = readRow(address)
            // Read-first storage would lose the preceding update on consecutive writes to the same row.
            val newTag = stage(tag(pc, savedHistory))
            def matches(value: Referable[UInt]): Node[Bool] =
                Node(value.asBits).bits(t + c + u - 1, c + u).asUInt === newTag
            val (priorRow, present, matched) = if pipelined then
                val bypass = regNext(pending & (address === write), false.B)
                val memory = regNext(raw)
                val equal = bypass ? (dontTouch(matches(data)), dontTouch(matches(memory)))
                (bypass ? (data, memory), bypass | regNext(live, false.B), equal)
            else (raw, live, matches(raw))
            val old = Node(priorRow.asBits)
            val stored = old.bits(t + c + u - 1, c + u).asUInt
            val bias = old.bits(c + u - 1, u).asUInt
            val useful = old.bits(u - 1, 0).asUInt
            val same = present & matched
            val longer = hits.drop(i + 1).foldLeft[Referable[Bool]](false.B)(_ | _)
            val provider = hits(i) & !longer
            val eligible = !hits(i) & !longer & !same
            val free = !present | (useful === 0.U(u))
            val candidate = eligible & free
            val allocate = Wire(Bool())
            val age = Wire(Bool())
            val correct = !(predictions(i) ^ taken)
            val differs = predictions(i) ^ prior(i)
            val trained = adjust(bias, taken, c)
            val strength = differs ? (adjust(useful, correct, u), useful)
            val fresh = taken ? ((1 << (c - 1)).U(c), ((1 << (c - 1)) - 1).U(c))
            val install = (newTag.asBits ## fresh.asBits ## 0.B(u)).asUInt
            val updated = (stored.asBits ## trained.asBits ## strength.asBits).asUInt
            val aged = (stored.asBits ## bias.asBits ## subWrap(useful, 1.U(u), u).asBits).asUInt
            // A replacement between lookup and resolution must not receive the old provider's update.
            val update = train & provider & same
            pending := allocate | update | (age & eligible & !free)
            payload := muxCase(aged, Seq(allocate -> install, update -> updated))
            when(commit) {
                rows.ref(destination) := data
                valid.ref(destination) := true.B
            }
            when(!resetN) {
                for j <- 0 until bank.entries do valid(j) := false.B
            }
            (hit, prediction, candidate, allocate, age)
        }
        val miss = train & wrong
        val blocked = !results.map(_._3).reduce(_ | _)
        results.zipWithIndex.foreach { case ((_, _, candidate, allocate, age), i) =>
            val earlier = results.take(i).foldLeft[Referable[Bool]](false.B)((any, entry) => any | entry._3)
            allocate := miss & candidate & !earlier
            age := miss & blocked
        }
        val evidence = results.foldLeft(Node(regNext(history, 0.U(h)).asBits)) { (bits, entry) =>
            Node(entry._2.asBits ## entry._1.asBits ## bits)
        }
        (muxCase(base, results.reverse.map(entry => (entry._1, entry._2))), evidence.asUInt)
