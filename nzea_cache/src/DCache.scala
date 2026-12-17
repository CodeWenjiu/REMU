package nzea_cache

import java.lang.foreign.Arena

import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_cache.bank.{CacheBank, CacheBankParameter}
import nzea_cache.config.{CacheParameter, CacheWritePolicy}
import nzea_cache.path.{CacheLookup, CacheQueue, CacheStage}
import nzea_rtl.bus.*
import nzea_rtl.bus.given
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

class DCacheLayers(parameter: CacheParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class DCacheIO(parameter: CacheParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())

    val top = Flipped(new LiteBusRW(parameter.addrWidth, parameter.dataWidth, parameter.userWidth, parameter.idWidth))

    val bottom =
        Aligned(new LiteBusRW(parameter.addrWidth, parameter.dataWidth, parameter.userWidth, parameter.idWidth))

class DCacheProbe(parameter: CacheParameter) extends DVBundle[CacheParameter, DCacheLayers](parameter)

@generator
object DCache extends Generator[CacheParameter, DCacheLayers, DCacheIO, DCacheProbe]:
    override def moduleName(parameter: CacheParameter): String = "DCache"

    def architecture(parameter: CacheParameter) =
        val io = summon[Interface[DCacheIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val c = parameter.config
        val aw = parameter.addrWidth
        val idxBits = c.indexBits
        val wayBits = c.wayBits
        val tagBits = c.tagBits(aw)
        val lineBeats = c.lineBeats(parameter.dataWidth)
        val wordOffBits = c.wordOffBits(parameter.dataWidth)
        val byteOffBits = log2Ceil(parameter.dataWidth / 8)
        val wordBits = parameter.dataWidth
        val strbBits = parameter.dataWidth / 8
        val rowWidth = c.rowWidth(aw)
        val padBits = rowWidth - tagBits - c.lineBits
        val isWriteBack = c.writePolicy == CacheWritePolicy.WriteBack

        val bank = CacheBank.instantiate(
            CacheBankParameter(
                aw,
                parameter.dataWidth,
                parameter.userWidth,
                parameter.idWidth,
                c,
                parameter.outstanding
            )
        )
        bank.io.clock := io.clock
        bank.io.resetN := io.resetN
        val queue = new CacheQueue(c, aw)(new LiteReq(aw, parameter.dataWidth, parameter.userWidth, parameter.idWidth))
        val stage = new CacheStage(c, aw, parameter.dataWidth, parameter.cacheable)(
            queue.stageReq.addr,
            queue.stageRows,
            queue.stageVd
        )

        val t1StoreSent = RegInit(false.B)
        val storeWritePending = RegInit(false.B)
        val storeWriteLanded = RegInit(false.B)
        val t1Store = queue.stageReq.wen
        val wbStoreHit = isWriteBack.B & t1Store & stage.hit & stage.cacheableHit

        val ackBits = 6
        val storeAcks = RegInit(0.U(ackBits))
        val storeRoom = storeAcks < 32.U(ackBits)
        val storesPending = storeAcks =/= 0.U(ackBits)

        val stageDt = Reg(Vec(c.ways, Bool()))
        val evictActive = RegInit(false.B)
        val evictRow = Reg(UInt(rowWidth))
        val evictSet = Reg(UInt(idxBits))
        val evictBeat = RegInit(0.U(math.max(1, wordOffBits)))
        val evictAckBits = log2Ceil(lineBeats + 1)
        val evictAcks = RegInit(0.U(evictAckBits))
        val evictAcksPending = if isWriteBack then evictAcks =/= 0.U(evictAckBits) else false.B

        val wbAckValid = RegInit(false.B)
        val wbAckUser = Reg(UInt(parameter.userWidth))
        val wbAckId = Reg(UInt(parameter.idWidth))

        val storeUpdate = queue.stageSettling & t1Store & stage.hit
        val storeDone = queue.stageValid & t1Store & t1StoreSent & (storeWriteLanded | !stage.hit)

        val near = Wire(new LiteBusRW(aw, parameter.dataWidth, parameter.userWidth, parameter.idWidth))
        val far = Wire(new LiteBusRW(aw, parameter.dataWidth, parameter.userWidth, parameter.idWidth))
        bufferConnect(near.req, far.req, BufferPolicy.Slice, "bottomSlice", None)
        near.resp.valid := far.resp.valid
        near.resp.bits :<>= far.resp.bits
        far.resp.ready := near.resp.ready
        io.bottom :<>= far

        val engineRunning = bank.io.bottom.resp.ready
        val loadHeld = RegInit(false.B)
        val evictAckEligible = isWriteBack.B & !engineRunning & !storesPending & evictAcksPending
        val evictAckFire = evictAckEligible & near.resp.valid

        val ackEligible = !engineRunning & storesPending & !loadHeld
        val ackValid = ackEligible & near.resp.valid
        val wbAckOffer = isWriteBack.B & wbAckValid & !ackValid & !loadHeld
        val loadValid = queue.stageValid & !t1Store & (!stage.miss | bank.io.fillReady)
        val loadData = stage.miss ? (bank.io.fillData, stage.word)
        val loadOffered = loadValid & !ackValid & !wbAckOffer
        loadHeld := loadOffered & !io.top.resp.ready
        io.top.resp.valid := ackValid | wbAckOffer | loadValid
        io.top.resp.bits.data := ackValid ? (near.resp.bits.data, wbAckOffer ? (0.U(wordBits), loadData))
        io.top.resp.bits.user := ackValid ? (near.resp.bits.user, wbAckOffer ? (wbAckUser, queue.stageReq.user))
        io.top.resp.bits.id := ackValid ? (near.resp.bits.id, wbAckOffer ? (wbAckId, queue.stageReq.id))
        val loadFire = loadOffered & io.top.resp.ready
        val ackFire = ackValid & io.top.resp.ready
        val wbAckFire = wbAckOffer & io.top.resp.ready

        bank.io.bottom.resp.valid := near.resp.valid & engineRunning
        bank.io.bottom.resp.bits :<= near.resp.bits
        near.resp.ready := engineRunning | evictAckEligible | (ackEligible & io.top.resp.ready)

        bank.io.rdAddr := queue.headReq.addr
        bank.io.rdEn := queue.headValid
        bank.io.vd :<= queue.stageVd
        bank.io.stageAddr := queue.stageReq.addr
        bank.io.miss := queue.stageSettling & stage.miss & !t1Store
        bank.io.missCacheable := stage.cacheableHit
        bank.io.hit := queue.stageSettling & stage.hit
        bank.io.hitWay := stage.way
        bank.io.ack := stage.miss & loadFire
        bank.io.engineFree := !storesPending & !(isWriteBack.B & (evictActive | evictAcksPending))

        val storeWayLine = CacheLookup.lineOf(c, aw, parameter.dataWidth)(queue.stageRows.ref(stage.way))
        val oldWord = Node(storeWayLine.data.ref(stage.view.word).asBits)
        val wdataBits = Node(queue.stageReq.wdata.asBits)
        val wstrbBits = Node(queue.stageReq.wstrb.asBits)
        val mergedWord =
            (strbBits - 1 to 0 by -1)
                .map(b => wstrbBits.bit(b) ? (wdataBits.bits(b * 8 + 7, b * 8), oldWord.bits(b * 8 + 7, b * 8)))
                .reduce(_ ## _)
                .asUInt
        val storeRow = Wire(new CacheLine(tagBits, lineBeats, wordBits))
        storeRow.tag := stage.tag
        for i <- 0 until lineBeats do
            storeRow.data.ref(i) :=
                (stage.view.word === i.U(wordOffBits)) ? (mergedWord, storeWayLine.data.ref(i))
        val storeRowBits = if padBits > 0 then storeRow.asBits.pad(rowWidth).asUInt else storeRow.asBits.asUInt

        bank.io.wrValid := storeUpdate
        bank.io.wrDirty := isWriteBack.B
        bank.io.wrSet := stage.view.set
        bank.io.wrWay := stage.way
        bank.io.wrData := storeRowBits

        val slotDone = loadFire | storeDone
        val evictBusy = isWriteBack.B & (evictActive | evictAcksPending)
        val promote = queue.headValid & (!queue.stageValid | slotDone) &
            (queue.headReq.wen ? (!bank.io.busy & !evictBusy, true.B))
        io.top.req.ready := queue.accept(promote)
        queue.advance(
            promote,
            slotDone,
            io.top.req.valid,
            io.top.req.bits,
            bank.io.rdRows,
            bank.io.vdBits
        )
        when(promote) {
            for way <- 0 until c.ways do stageDt(way) := bank.io.dtBits.ref(way)
        }

        def counters(): Unit =
            val hits = parameter.stats.stat("hit", CacheRegions.Cache, "loads answered by the cache")
            val misses = parameter.stats.stat("miss", CacheRegions.Cache, "loads the cache had to refill")
            val uncached = parameter.stats.stat("uncached", CacheRegions.Cache, "loads outside the cacheable windows")
            val stores = parameter.stats.stat("store", CacheRegions.Cache, "stores handled by the cache")
            hits.inc(queue.stageSettling & stage.hit & !t1Store)
            misses.inc(queue.stageSettling & stage.miss & stage.cacheableHit & !t1Store & !bank.io.fillMatch)
            uncached.inc(queue.stageSettling & !stage.cacheableHit & !t1Store)
            stores.inc(queue.stageSettling & t1Store)

        if parameter.flow.counters then counters()

        val engineBusy = bank.io.busy
        val evictLine = CacheLookup.lineOf(c, aw, parameter.dataWidth)(evictRow)
        val evictAddr: Node[UInt] =
            if wordOffBits > 0 then
                (evictLine.tag.asBits ## evictSet.asBits ## evictBeat.asBits ## 0.B(byteOffBits)).asUInt
            else (evictLine.tag.asBits ## evictSet.asBits ## 0.B(byteOffBits)).asUInt
        val evictWord: Referable[UInt] =
            if lineBeats == 1 then evictLine.data.ref(0)
            else evictLine.data.ref(evictBeat)
        val evictReq = isWriteBack.B & evictActive & !engineBusy & !storesPending
        val storeReq = queue.stageValid & t1Store & !wbStoreHit & !t1StoreSent & !engineBusy & !evictBusy & storeRoom

        near.req.valid := bank.io.bottom.req.valid | evictReq | storeReq
        near.req.bits.addr := engineBusy ? (bank.io.bottom.req.bits.addr, evictReq ? (evictAddr, queue.stageReq.addr))
        near.req.bits.wdata := engineBusy ? (
            bank.io.bottom.req.bits.wdata,
            evictReq ? (evictWord, queue.stageReq.wdata)
        )
        near.req.bits.wen := engineBusy ? (bank.io.bottom.req.bits.wen, true.B)
        near.req.bits.wstrb := engineBusy ? (
            bank.io.bottom.req.bits.wstrb,
            evictReq ? (((BigInt(1) << strbBits) - 1).U(strbBits), queue.stageReq.wstrb)
        )
        near.req.bits.user := engineBusy ? (
            bank.io.bottom.req.bits.user,
            evictReq ? (0.U(parameter.userWidth), queue.stageReq.user)
        )
        near.req.bits.id := engineBusy ? (
            bank.io.bottom.req.bits.id,
            evictReq ? (0.U(parameter.idWidth), queue.stageReq.id)
        )
        bank.io.bottom.req.ready := near.req.ready
        val evictFire = evictReq & near.req.ready
        val storeFire = storeReq & near.req.ready

        storeAcks := addWrap(
            storeAcks,
            subWrap(storeFire ? (1.U(ackBits), 0.U(ackBits)), ackFire ? (1.U(ackBits), 0.U(ackBits)), ackBits),
            ackBits
        )

        if isWriteBack then
            val victimDirty = queue.stageVd.ref(bank.io.victimWay) & stageDt.ref(bank.io.victimWay)
            val startEvict =
                queue.stageSettling & stage.miss & !t1Store & stage.cacheableHit & !bank.io.fillMatch & victimDirty
            when(startEvict) {
                evictActive := true.B
                evictRow := queue.stageRows.ref(bank.io.victimWay)
                evictSet := stage.view.set
                evictBeat := 0.U(math.max(1, wordOffBits))
            }
            when(evictFire) {
                if lineBeats == 1 then evictActive := false.B
                else
                    when(evictBeat === (lineBeats - 1).U(wordOffBits)) { evictActive := false.B }
                        .otherwise { evictBeat := addWrap(evictBeat, 1.U(wordOffBits), wordOffBits) }
            }
            evictAcks := addWrap(
                evictAcks,
                subWrap(
                    evictFire ? (1.U(evictAckBits), 0.U(evictAckBits)),
                    evictAckFire ? (1.U(evictAckBits), 0.U(evictAckBits)),
                    evictAckBits
                ),
                evictAckBits
            )
            when(queue.stageSettling & wbStoreHit) {
                wbAckValid := true.B
                wbAckUser := queue.stageReq.user
                wbAckId := queue.stageReq.id
            }
            when(wbAckFire) {
                wbAckValid := false.B
                t1StoreSent := true.B
            }

        when(storeUpdate) { storeWritePending := true.B }
        when(storeWritePending) { storeWriteLanded := true.B }
        when(storeFire) { t1StoreSent := true.B }
        val t1Retire = promote | slotDone
        when(t1Retire) {
            t1StoreSent := false.B
            storeWritePending := false.B
            storeWriteLanded := false.B
        }
