package nzea_core.front.ifu.bp

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.CoreConfig
import nzea_core.back.BpUpdate
import nzea_core.isa.Isa
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class PhtParameter(isa: Isa, defaultPc: Long, entries: Int, useRegs: Boolean, ahead: Boolean) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)
    require(entries >= 2 && (entries & (entries - 1)) == 0, s"pht entries must be a power of two >= 2, got $entries")

given upickle.default.ReadWriter[PhtParameter] = upickle.default.macroRW

class PhtLayers(parameter: PhtParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class PhtIO(parameter: PhtParameter) extends HWBundle(parameter):
    private val width = parameter.config.width
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())

    /** The pc being predicted: the read is issued with it, and the answer is out a cycle later. */
    val lookup_pc = Flipped(UInt(width))
    val pred_taken = Aligned(Bool())
    val count = Aligned(UInt(BpUpdate.phtCountBits))

    /** One resolution to train on: the branch's pc, its outcome, and the counter its fetch read. */
    val update_valid = Flipped(Bool())
    val update_pc = Flipped(UInt(width))
    val update_taken = Flipped(Bool())
    val update_count = Flipped(UInt(BpUpdate.phtCountBits))

class PhtProbe(parameter: PhtParameter) extends DVBundle[PhtParameter, PhtLayers](parameter)

/** Direction table: one 2-bit saturating counter per pc-indexed slot, the counter's high bit the prediction.
  *
  * The table watches every resolved branch and learns its bias: a counter saturates toward taken or not-taken and only
  * the sign (the high bit) is read, so one unexpected outcome cannot flip a prediction the branch had been consistently
  * making. A no-history table on purpose — loops and strongly biased branches need none.
  */
@generator
object Pht extends Generator[PhtParameter, PhtLayers, PhtIO, PhtProbe]:
    override def moduleName(parameter: PhtParameter): String = "Pht"

    def architecture(parameter: PhtParameter) =
        val io = summon[Interface[PhtIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val entries = parameter.entries
        val indexBits = log2Ceil(entries)

        /** A pc's slot: the word-aligned pc's low bits. */
        def indexOf(pc: Referable[UInt]): Node[UInt] = Node(pc.asBits).bits(indexBits + 1, 2).asUInt

        def saturating(count: Referable[UInt], taken: Referable[Bool]): Referable[UInt] =
            val bumped = (count + 1.U(BpUpdate.phtCountBits)).asBits.bits(BpUpdate.phtCountBits - 1, 0).asUInt
            val dropped = (count - 1.U(BpUpdate.phtCountBits)).asBits.bits(BpUpdate.phtCountBits - 1, 0).asUInt
            val max = ((1 << BpUpdate.phtCountBits) - 1).U(BpUpdate.phtCountBits)
            val onTaken: Referable[UInt] = (count === max) ? (max, bumped)
            val onNotTaken: Referable[UInt] =
                (count === 0.U(BpUpdate.phtCountBits)) ? (0.U(BpUpdate.phtCountBits), dropped)
            taken ? (onTaken, onNotTaken)

        val wEn = RegInit(false.B)
        val wAddr = Reg(UInt(indexBits))
        val wData = Reg(UInt(BpUpdate.phtCountBits))
        wEn := io.update_valid
        wAddr := indexOf(io.update_pc)
        wData := saturating(io.update_count, io.update_taken)
        val count = Wire(UInt(BpUpdate.phtCountBits))
        if parameter.useRegs then
            // Registering the index moves the mux off the redirect path. Delay writes by the same edge
            // so a simultaneous lookup and update still returns the old counter.
            val counters = Reg(Vec(entries, UInt(BpUpdate.phtCountBits)))
            val lookup = RegInit(0.U(indexBits))
            val pending = RegInit(false.B)
            val address = Reg(UInt(indexBits))
            val data = Reg(UInt(BpUpdate.phtCountBits))
            lookup := indexOf(io.lookup_pc)
            pending := wEn
            address := wAddr
            data := wData
            for i <- 0 until entries do
                when(pending & (address === i.U(indexBits))) { counters(i) := data }
                when(!io.resetN.asBool) { counters(i) := 0.U(BpUpdate.phtCountBits) }
            if parameter.ahead then
                val decoded = (0 until entries).map(i => dontTouch(lookup === i.U(indexBits)))
                val select = decoded.reverse.map(x => Node(x.asBits)).reduce((a, b) => Node(a ## b)).asUInt
                count := mux1H(select, (0 until entries).map(i => counters(i)), BpUpdate.phtCountBits)
            else count := counters.ref(lookup)
        else
            val table = SyncRam.instantiate(
                SyncRamParameter(BpUpdate.phtCountBits, entries, SyncRamPorts.OneR1W, SyncRamReadUnderWrite.ReadFirst)
            )
            table.io.clock := io.clock
            table.io.rEn := true.B
            table.io.rAddr := indexOf(io.lookup_pc)
            table.io.wEn := wEn
            table.io.wAddr := wAddr
            table.io.wData := wData
            val written = Reg(Vec(entries, Bool()))
            for i <- 0 until entries do
                when(wEn & (wAddr === i.U(indexBits))) { written(i) := true.B }
                when(!io.resetN.asBool) { written(i) := false.B }
            val readTrained = RegInit(false.B)
            readTrained := written.ref(indexOf(io.lookup_pc))
            count := readTrained ? (table.io.rData, 0.U(BpUpdate.phtCountBits))
        io.pred_taken := Node(count.asBits).bit(BpUpdate.phtCountBits - 1)
        io.count := count
