package nzea_cache.bank

import java.lang.foreign.Arena

import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_cache.CacheLine
import nzea_cache.config.{CacheConfig, CacheStorageKind}
import nzea_cache.path.CacheLookup
import nzea_rtl.bus.*
import nzea_rtl.bus.given
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class CacheBankParameter(
    addrWidth: Int,
    dataWidth: Int,
    userWidth: Int,
    idWidth: Int,
    config: CacheConfig,
    outstanding: Int
) extends Parameter:
    require(addrWidth >= 1, s"addrWidth must be >= 1, got $addrWidth")
    require(dataWidth >= 8 && dataWidth % 8 == 0, s"dataWidth must be a whole number of bytes, got $dataWidth")
    require(userWidth >= 1, s"userWidth must be >= 1, got $userWidth")
    require(idWidth >= 1, s"idWidth must be >= 1, got $idWidth")
    require(config.tagBits(addrWidth) >= 1, s"the address has no room for a tag: ${config.tagBits(addrWidth)} bits")
    require(config.lineBeats(dataWidth) >= 1, s"a line of ${config.lineBytes} bytes has no beats of $dataWidth bits")
    require(outstanding >= 1, s"outstanding must be >= 1, got $outstanding")

    require(
        config.storage == CacheStorageKind.Registers,
        s"the split read is a flop array's — a narrow tag port beside the row port; a macro reads whole rows on one " +
            s"port, got ${config.storage.name}"
    )

given upickle.default.ReadWriter[CacheBankParameter] = upickle.default.macroRW

class CacheBankLayers(parameter: CacheBankParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class CacheBankIO(parameter: CacheBankParameter) extends HWBundle(parameter):
    private val c = parameter.config
    private val idxBits = c.indexBits
    private val wayBits = c.wayBits
    private val rowWidth = c.rowWidth(parameter.addrWidth)

    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())

    val rdAddr = Flipped(UInt(parameter.addrWidth))
    val rdEn = Flipped(Bool())
    val rdRows = Aligned(Vec(c.ways, UInt(rowWidth)))
    val vdBits = Aligned(Vec(c.ways, Bool()))
    val dtBits = Aligned(Vec(c.ways, Bool()))

    val stageAddr = Flipped(UInt(parameter.addrWidth))
    val vd = Flipped(Vec(c.ways, Bool()))
    val miss = Flipped(Bool())
    val missCacheable = Flipped(Bool())
    val hit = Flipped(Bool())
    val hitWay = Flipped(UInt(wayBits))
    val victimWay = Aligned(UInt(wayBits))

    val wrValid = Flipped(Bool())
    val wrDirty = Flipped(Bool())
    val wrSet = Flipped(UInt(idxBits))
    val wrWay = Flipped(UInt(wayBits))
    val wrData = Flipped(UInt(rowWidth))

    /** The fill: the engine's active line, matched against the stage's request — a miss is served from here the moment
      * its own beat lands, before the line is installed, and a request of the same line staged behind it rides the same
      * fill. `fillMatch` alone says the line is the active one, which is what keeps a fill-served miss from being
      * counted — and recorded — as one that went to memory.
      */
    val fillMatch = Aligned(Bool())
    val fillReady = Aligned(Bool())
    val fillData = Aligned(UInt(parameter.dataWidth))

    /** The acknowledgment of the one answer the cache took, whether the engine is running at all, and the cache's own
      * gate on starting it — a data cache waits for its stores' acknowledgments to drain, so none of them is left to be
      * mistaken for a refill's beat.
      */
    val ack = Flipped(Bool())
    val engineFree = Flipped(Bool())
    val busy = Aligned(Bool())

    /** The engine's memory side, whole: the cache shares the port with writes of its own, so the arbitration is its. */
    val bottom =
        Aligned(new LiteBusRW(parameter.addrWidth, parameter.dataWidth, parameter.userWidth, parameter.idWidth))

class CacheBankProbe(parameter: CacheBankParameter) extends DVBundle[CacheBankParameter, CacheBankLayers](parameter)

/** The array side every cache shares: the line store, the refill engine, and the control that serves a miss from memory
  * — the slot the stage's miss is recorded in, the install that writes the answered line back, and the replacement
  * state that picks its way. It knows nothing of a request beyond its address, so an instruction cache ties the write
  * port off and a data cache shares it with its stores' updates, without either of them being a mode of this module.
  */
@generator
object CacheBank extends Generator[CacheBankParameter, CacheBankLayers, CacheBankIO, CacheBankProbe]:

    override def moduleName(parameter: CacheBankParameter): String =
        val c = parameter.config
        s"CacheBank_sets${c.sets}_ways${c.ways}_lineBytes${c.lineBytes}" +
            s"_${c.replacement.name}_${c.storage.name}" +
            s"_addrWidth${parameter.addrWidth}_dataWidth${parameter.dataWidth}" +
            s"_userWidth${parameter.userWidth}_idWidth${parameter.idWidth}_outstanding${parameter.outstanding}"

    def architecture(parameter: CacheBankParameter) =
        val io = summon[Interface[CacheBankIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val c = parameter.config
        val aw = parameter.addrWidth
        val idxBits = c.indexBits
        val wayBits = c.wayBits
        val tagBits = c.tagBits(aw)
        val lineBeats = c.lineBeats(parameter.dataWidth)
        val wordOffBits = c.wordOffBits(parameter.dataWidth)
        val wordBits = parameter.dataWidth
        val rowWidth = c.rowWidth(aw)
        val padBits = rowWidth - tagBits - c.lineBits

        val storage =
            CacheStorage.instantiate(CacheStorageParameter(c.sets, c.ways, rowWidth, tagBits, c.lineBits, c.storage))
        storage.io.clock := io.clock
        storage.io.resetN := io.resetN
        val refill = CacheRefill.instantiate(
            CacheRefillParameter(
                aw,
                parameter.dataWidth,
                parameter.userWidth,
                parameter.idWidth,
                lineBeats,
                parameter.outstanding
            )
        )
        refill.io.clock := io.clock
        refill.io.resetN := io.resetN
        val repl = new ReplacementState(c.sets, c.ways, c.replacement)

        // The slot is written when the miss settles and stands until the engine takes it, so a miss settling in the
        // same cycle the engine finishes the previous one is not lost. The engine latches it at its start: a later miss
        // (of another line) may settle while the engine still runs, recording the *next* refill — so the running
        // install must not read this shape.
        val missPending = RegInit(false.B)
        val missAddr = Reg(UInt(aw))
        val missSet = Reg(UInt(idxBits))
        val missTag = Reg(UInt(tagBits))
        val missWay = Reg(UInt(wayBits))
        val missCacheable = RegInit(false.B)

        val runSet = Reg(UInt(idxBits))
        val runTag = Reg(UInt(tagBits))
        val runWay = Reg(UInt(wayBits))
        val runCacheable = RegInit(false.B)

        val touchPending = RegInit(false.B)
        val touchSet = Reg(UInt(idxBits))
        val touchWay = Reg(UInt(wayBits))

        val stageView = CacheLookup.addrOf(c, aw, parameter.dataWidth)(io.stageAddr)
        val effectiveVd = (0 until c.ways).map { w =>
            io.vd.ref(w) | (refill.io.busy & runCacheable & (runSet === stageView.set) & (runWay === w.U(wayBits)))
        }
        val freeWay = muxCase(0.U(wayBits), (0 until c.ways).map(w => (!effectiveVd(w), w.U(wayBits))))
        val hasFree = effectiveVd.map(!_).foldLeft(false.B: Referable[Bool])(_ | _)
        val victim = hasFree ? (freeWay, repl.way(stageView.set))
        io.victimWay := victim

        // The stage's request is matched against the engine's active line (the line base, or the word itself when
        // uncached) and the beat it wants; that beat's word is readable from the first response on, so a request captured
        // before the install is answered from here, not the stale row. A cacheable line stands until the next refill
        // starts; an uncached one only until its answer is taken — the next access to the same address goes to memory.
        val cntW = log2Ceil(lineBeats + 1)
        val activeValid = RegInit(false.B)
        when(refill.io.start) {
            activeValid := true.B
            runSet := missSet
            runTag := missTag
            runWay := missWay
            runCacheable := missCacheable
        }
        when(io.ack & !runCacheable) { activeValid := false.B }
        val stageLine =
            io.missCacheable ? (
                CacheLookup.lineBase(c)(stageView),
                CacheLookup.wordAligned(c, parameter.dataWidth)(stageView)
            )
        val stageBeat = io.missCacheable ? (stageView.word, 0.U(wordOffBits))
        // A cacheable request matches only a cacheable refill, and an uncached one only an uncached.
        val sameKind = io.missCacheable ? (runCacheable, !runCacheable)
        val activeMatch = activeValid & sameKind & (refill.io.lineAddr === stageLine)
        val lineNode = Node(refill.io.line.asBits)
        io.fillMatch := activeMatch
        io.fillReady := activeMatch & (refill.io.received > stageBeat.asBits.pad(cntW).asUInt)
        io.fillData := muxTree(
            stageBeat,
            (0 until lineBeats).map(i => lineNode.bits(i * wordBits + wordBits - 1, i * wordBits).asUInt)
        )

        // A miss is what it serves; a request outside the windows is the same stream with one beat, and the flag only
        // decides whether the line is installed.
        val missView = CacheLookup.addrOf(c, aw, parameter.dataWidth)(missAddr)
        refill.io.start := missPending & !refill.io.busy & io.engineFree
        refill.io.startAddr :=
            missCacheable ? (
                CacheLookup.lineBase(c)(missView),
                CacheLookup.wordAligned(c, parameter.dataWidth)(missView)
            )
        refill.io.startUncached := !missCacheable
        when(refill.io.start) { missPending := false.B }

        val rdView = CacheLookup.addrOf(c, aw, parameter.dataWidth)(io.rdAddr)
        storage.io.rdSet := rdView.set
        storage.io.rdEn := io.rdEn
        storage.io.vdSet := rdView.set
        io.rdRows :<= storage.io.rdRows
        io.vdBits :<= storage.io.vdBits
        io.dtBits :<= storage.io.dtBits

        val installed = Wire(new CacheLine(tagBits, lineBeats, wordBits))
        installed.tag := runTag
        installed.data :<= refill.io.line.asBits.asVec(UInt(wordBits))
        val installRow = if padBits > 0 then installed.asBits.pad(rowWidth).asUInt else installed.asBits.asUInt
        val install = refill.io.install & runCacheable
        storage.io.wrEn := install | io.wrValid
        storage.io.wrSet := install ? (runSet, io.wrSet)
        storage.io.wrWay := install ? (runWay, io.wrWay)
        storage.io.wrData := install ? (installRow, io.wrData)
        storage.io.vdWrEn := install
        storage.io.vdWrSet := runSet
        storage.io.vdWrWay := runWay
        storage.io.vdWrVal := true.B
        storage.io.dtSet := rdView.set
        storage.io.dtWrEn := install | (io.wrValid & io.wrDirty)
        storage.io.dtWrSet := install ? (runSet, io.wrSet)
        storage.io.dtWrWay := install ? (runWay, io.wrWay)
        storage.io.dtWrVal := !install
        when(install) { repl.touch(runSet, runWay) }

        // A miss of the active line rides the fill: it neither waits for the engine nor is recorded — the slot already
        // holds the line's install, and a second record would refill the same line again once the engine freed.
        when(io.miss) {
            when(!activeMatch) {
                missPending := true.B
                missAddr := io.stageAddr
                missSet := stageView.set
                missTag := stageView.tag
                missWay := victim
                missCacheable := io.missCacheable
            }
        }
        when(io.hit) {
            touchPending := true.B
            touchSet := stageView.set
            touchWay := io.hitWay
        }.otherwise { touchPending := false.B }
        when(touchPending) { repl.touch(touchSet, touchWay) }

        io.busy := refill.io.busy
        io.bottom :<>= refill.io.bottom
