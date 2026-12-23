package nzea_core.back.mem

import java.lang.foreign.Arena

import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.CoreConfig
import nzea_core.back.{viewOf, Back, ExecSlot, FuView, MemFace, QueueFace}
import nzea_core.back.int.AluStyle
import nzea_core.isa.{CsrType, Isa}
import nzea_rtl.bus.LiteBusRW
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

object MmioWindow:

    def blocks(base: BigInt, size: BigInt): Seq[(BigInt, Int)] =
        if size <= 0 then Seq.empty
        else
            val bits = if base == 0 then size.bitLength - 1 else math.min(base.lowestSetBit, size.bitLength - 1)
            val span = BigInt(1) << bits
            (base, bits) +: blocks(base + span, size - span)

    def parse(range: String): (BigInt, BigInt) =
        def hex(text: String): BigInt = BigInt(text.trim.stripPrefix("0x").replace("_", ""), 16)
        range.split(":") match
            case Array(base, size) => (hex(base), hex(size))
            case _                 => throw new IllegalArgumentException(s"expected a base:size window, got '$range'")

case class MemPathParameter(
    isa: Isa,
    defaultPc: Long,
    mmioRanges: Seq[String],
    mem: MemPolicy,
    lsqDepth: Int,
    alu: AluStyle
) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)
    val windows: Seq[(BigInt, BigInt)] = mmioRanges.map(MmioWindow.parse)
    require(mem.storeBufferDepth == 0 || lsqDepth > 0, "store buffer requires a completion queue")

given upickle.default.ReadWriter[MemPathParameter] = upickle.default.macroRW

class MemPathLayers(parameter: MemPathParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class LsuInput(config: CoreConfig) extends Bundle:
    val op = Aligned(UInt(MemOp.set(config.isa).width))
    val base = Aligned(UInt(config.width))
    val offset = Aligned(UInt(config.width))
    val storeData = Aligned(UInt(config.width))
    val nextPc = Aligned(UInt(config.width))

object LsuInput:

    given FuView[LsuInput] with

        def view(u: Referable[ExecSlot], config: CoreConfig)(using
            Arena,
            Context,
            Block,
            sourcecode.File,
            sourcecode.Line,
            sourcecode.Name.Machine,
            InstanceContext,
            TypeImpl
        ): Wire[LsuInput] =
            val in = Wire(new LsuInput(config))
            in.op := MemOp.set(config.isa).payload(u.op)
            in.base := u.src.ref(0)
            in.offset := u.src.ref(1)
            in.storeData := u.src.ref(2)
            in.nextPc := u.next_pc
            in

class MemPathIO(parameter: MemPathParameter) extends HWBundle(parameter):
    private val width = parameter.config.width
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())

    val path = Flipped(new MemFace(parameter.config))
    val queue = Flipped(new QueueFace(parameter.config, parameter.mem, parameter.lsqDepth))

    val dbus = Aligned(MemPath.dbusType(parameter.config))
    val drained = Aligned(Bool())

class MemPathProbe(parameter: MemPathParameter) extends DVBundle[MemPathParameter, MemPathLayers](parameter)

/** Store retirement and bus completion are distinct. The former requires an irrevocable request, the latter its ACK.
  * Neither outstanding reads nor writes can be forgotten on a retirement flush.
  */
@generator
object MemPath extends Generator[MemPathParameter, MemPathLayers, MemPathIO, MemPathProbe]:
    override def moduleName(parameter: MemPathParameter): String = "MemPath"

    val busIdWidth: Int = 1
    val maxStores: Int = 32

    def dbusType(config: CoreConfig) =
        new LiteBusRW(config.width, config.width, DbusUser.userWidth, busIdWidth)

    def architecture(parameter: MemPathParameter) =
        val io = summon[Interface[MemPathIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val width = parameter.config.width
        val uopValid = io.path.issue.valid
        val u = io.path.issue.bits
        val lsuIn = u.viewOf[LsuInput](parameter.config)

        val lsuOps = LsuOp.set(parameter.config.isa)
        val op: Referable[UInt] = lsuIn.op
        val isStore = LsuOp.isStore(op, lsuOps)

        val addr =
            if parameter.alu == AluStyle.Carry then addWrap(lsuIn.base, lsuIn.offset, width)
            else prefixAdder(lsuIn.base, lsuIn.offset, false.B, width)
        val addrBits: Node[Bits] = Node(addr.asBits)
        val lanes = width / 8
        val offsetWidth = log2Ceil(lanes)
        val offset: Node[UInt] = addrBits.bits(offsetWidth - 1, 0).asUInt
        val wordAddr: Node[UInt] = (addrBits.bits(width - 1, offsetWidth) ## 0.B(offsetWidth)).asUInt

        val byteStrb: Referable[UInt] = muxTree(offset, (0 until lanes).map(i => (BigInt(1) << i).U(lanes)))
        val halfStrb: Referable[UInt] = muxTree(offset, (0 until lanes).map(i => (BigInt(3) << (i & ~1)).U(lanes)))
        val wordStrb: Referable[UInt] = muxTree(offset, (0 until lanes).map(i => (BigInt(0xf) << (i & ~3)).U(lanes)))
        val doubleStrb: Referable[UInt] = ((BigInt(1) << lanes) - 1).U(lanes)
        val zeroStrb: Referable[UInt] = BigInt(0).U(lanes)

        def writeStrobe() =
            def strobe(v: LsuOp): Referable[UInt] = v match
                case LsuOp.SB                                                                      => byteStrb
                case LsuOp.SH                                                                      => halfStrb
                case LsuOp.SW                                                                      => wordStrb
                case LsuOp.SD                                                                      => doubleStrb
                case LsuOp.LB | LsuOp.LH | LsuOp.LW | LsuOp.LBU | LsuOp.LHU | LsuOp.LWU | LsuOp.LD => zeroStrb
            mux1H(op, lsuOps.variants.map(strobe), lanes)

        def loadMask() =
            def mask(v: LsuOp): Referable[UInt] = v match
                case LsuOp.LB | LsuOp.LBU                      => byteStrb
                case LsuOp.LH | LsuOp.LHU                      => halfStrb
                case LsuOp.LW | LsuOp.LWU                      => wordStrb
                case LsuOp.LD                                  => doubleStrb
                case LsuOp.SB | LsuOp.SH | LsuOp.SW | LsuOp.SD => zeroStrb
            mux1H(op, lsuOps.variants.map(mask), lanes)

        def storeWord() =
            val storeData: Node[Bits] = Node(lsuIn.storeData.asBits)
            muxTree(offset, (0 until lanes).map(i => (storeData << (i * 8)).bits(width - 1, 0)))

        def matchesWindow(base: BigInt, size: BigInt): Referable[Bool] =
            val carry = parameter.alu == AluStyle.Carry
            // A LUT6 checks two carries with independent inputs, or four with five base bits and one shared sign.
            def groupBits(hi: Int): Int =
                if !carry then 6 else if hi >= Back.memOffsetWidth + 3 then 4 else 2
            val low = (base | size).lowestSetBit
            if carry && low >= 6 && low < width then
                val x = Node(lsuIn.base.asBits)
                val y = Node(lsuIn.offset.asBits)
                val upperX = x.bits(width - 1, low)
                val upperY = y.bits(width - 1, low)
                val bits = width - low
                val mask = (BigInt(1) << bits) - 1
                val first = base >> low
                val count = size >> low
                // Three input pairs fit a LUT6; three groups need just five generate/propagate terms.
                def groupCarry(start: Int, end: Int, carryIn: Boolean): Referable[Bool] =
                    if end - start > 9 then
                        val a = x.bits(end - 1, start).asUInt
                        val notB = Node(~y.bits(end - 1, start)).asUInt
                        if carryIn then a >= notB else a > notB
                    else
                        (start until end by 3).foldLeft(carryIn.B: Referable[Bool]): (carry, lo) =>
                            val hi = math.min(lo + 3, end) - 1
                            val a = x.bits(hi, lo).asUInt
                            val notB = Node(~y.bits(hi, lo)).asUInt
                            val generate = dontTouch(a > notB)
                            val propagate = dontTouch(a === notB)
                            generate | (propagate & carry)
                val incoming =
                    if low <= 9 then groupCarry(0, low, false)
                    else
                        val split = low / 2
                        val loCarry = groupCarry(0, split, false)
                        val withCarry = dontTouch(groupCarry(split, low, true))
                        val withoutCarry = dontTouch(groupCarry(split, low, false))
                        loCarry ? (withCarry, withoutCarry)
                if low >= Back.memOffsetWidth then
                    // Back sign-extends I/S offsets, so the page delta is carry minus sign. Keep full-width inputs exact.
                    def inPages(page: Node[Bits], start: BigInt): Referable[Bool] =
                        MmioWindow
                            .blocks(start & mask, count)
                            .foldLeft(false.B: Referable[Bool]): (acc, block) =>
                                val (target, skip) = block
                                if skip >= bits then true.B
                                else
                                    acc | (page.bits(bits - 1, skip).asUInt === ((target & mask) >> skip).U(
                                        bits - skip
                                    ))
                    val sign = upperY.bit(0)
                    val same = inPages(upperX, first)
                    val up = inPages(upperX, first - 1)
                    val down = inPages(upperX, first + 1)
                    val near = incoming ? (sign ? (same, up), sign ? (down, same))
                    val uniform = upperY.asUInt === fill(bits, sign).asUInt
                    uniform ? (near, inPages(addrBits.bits(width - 1, low), first))
                else
                    def hit(target: BigInt, ignored: Int) =
                        sumMatchesGrouped(
                            upperX.asUInt,
                            upperY.asUInt,
                            target.U(bits),
                            bits,
                            ignored,
                            hi => groupBits(hi + low)
                        )
                    val last = first + count - 1
                    val inner = MmioWindow
                        .blocks(first, last - first)
                        .foldLeft(false.B: Referable[Bool]): (acc, block) =>
                            acc | hit(block._1, block._2)
                    val before = dontTouch(hit((first - 1) & mask, 0))
                    val end = dontTouch(hit(last, 0))
                    inner | (incoming ? (before, end))
            else
                MmioWindow
                    .blocks(base, size)
                    .foldLeft(false.B: Referable[Bool]): (acc, block) =>
                        val (target, ignored) = block
                        if ignored >= width then true.B
                        else
                            acc | sumMatchesGrouped(
                                lsuIn.base,
                                lsuIn.offset,
                                target.U(width),
                                width,
                                ignored,
                                groupBits
                            )

        val isMmio = parameter.windows
            .filter(_._2 > 0)
            .foldLeft(false.B: Referable[Bool]): (acc, window) =>
                acc | matchesWindow(window._1, window._2)

        val responseTag = DbusUser.tagOf(io.dbus.resp.bits.user)
        val isAck = Node(responseTag.asBits).bit(DbusUser.loadBits)
        val countWidth = log2Ceil(maxStores + 1)
        val pendingStores = RegInit(0.U(countWidth))
        val storeRoom = pendingStores < maxStores.U(countWidth)

        val loadTags = 1 << DbusUser.loadBits
        val outstanding = Reg(Vec(loadTags, Bool()))
        val pendingLoads = RegInit(false.B)
        val nextTag = RegInit(0.U(DbusUser.loadBits))
        val tagSelect = (0 until loadTags).map(i => nextTag === i.U(DbusUser.loadBits))
        val tagBusy = RegInit(false.B)

        val wstrb = writeStrobe()
        val wdata = storeWord().asUInt

        val canIssue = io.queue.canAccept & !io.queue.flushRisk
        val sent = RegInit(false.B)
        val curTag = Reg(UInt(DbusUser.tagWidth))
        val waiting = sent & !io.path.issue.first
        val active = uopValid & !waiting & canIssue
        val flushIn: Referable[Bool] = io.queue.flush.getOrElse(false.B)

        val loadTag = nextTag.asBits.pad(DbusUser.tagWidth).asUInt
        val storeTag = DbusUser.storeTag.U(DbusUser.tagWidth)
        val tag = isStore ? (storeTag, loadTag)
        val reqTag = waiting ? (curTag, tag)
        io.dbus.req.bits.id := 0.U(busIdWidth)

        final case class ForwardedLoad(
            valid: Referable[Bool],
            tag: Referable[UInt],
            data: Referable[UInt],
            offset: Referable[UInt],
            op: Referable[UInt]
        )
        final case class Access(
            uopBusFire: Referable[Bool],
            busStoreFire: Referable[Bool],
            busLoadAllocate: Referable[Bool],
            sbEmpty: Referable[Bool],
            sbPush: Referable[Bool],
            fwdHit: Referable[Bool],
            response: ForwardedLoad
        )

        val sbDepth = parameter.mem.storeBufferDepth
        val access = if sbDepth == 0 then
            val store = active & isStore & io.queue.irrevocable & storeRoom
            val load = active & !isStore & !tagBusy
            val candidate = store | load
            val permitted = io.queue.irrevocable | !isMmio
            val grant = candidate & io.dbus.req.ready
            io.dbus.req.valid := candidate & permitted
            io.dbus.req.bits.addr := wordAddr
            io.dbus.req.bits.wdata := wdata
            io.dbus.req.bits.wen := isStore
            io.dbus.req.bits.wstrb := wstrb
            io.dbus.req.bits.user := DbusUser.pack(reqTag)
            Access(
                uopBusFire = grant & permitted,
                busStoreFire = store & io.dbus.req.ready,
                busLoadAllocate = (load & io.dbus.req.ready) & permitted,
                sbEmpty = true.B,
                sbPush = false.B,
                fwdHit = false.B,
                response = ForwardedLoad(
                    false.B,
                    0.U(DbusUser.tagWidth),
                    0.U(width),
                    0.U(offsetWidth),
                    0.U(lsuOps.width)
                )
            )
        else
            val sbPtrW = log2Ceil(sbDepth)
            val sbValid = Reg(Vec(sbDepth, Bool()))
            val sbCommitted = Reg(Vec(sbDepth, Bool()))
            val sbAddr = Reg(Vec(sbDepth, UInt(width)))
            val sbData = Reg(Vec(sbDepth, UInt(width)))
            val sbStrb = Reg(Vec(sbDepth, UInt(lanes)))
            val sbHead = RegInit(0.U(sbPtrW))
            val sbCommit = RegInit(0.U(sbPtrW))
            val sbTail = RegInit(0.U(sbPtrW))

            val sbRespValid = RegInit(false.B)
            val sbRespTag = Reg(UInt(DbusUser.tagWidth))
            val sbRespData = Reg(UInt(width))
            val sbRespOffset = Reg(UInt(offsetWidth))
            val sbRespOp = Reg(UInt(lsuOps.width))

            val empty = !(0 until sbDepth).map(i => sbValid.ref(i)).foldLeft(false.B: Referable[Bool])(_ | _)
            val full = (0 until sbDepth).map(i => sbValid.ref(i)).foldLeft(true.B: Referable[Bool])(_ & _)

            val lmask = loadMask()
            val lmaskBits: Node[Bits] = Node(lmask.asBits)
            val ageIndices = (0 until sbDepth).map(k => addWrap(sbHead, k.U(sbPtrW), sbPtrW))
            val overlaps = ageIndices.map { idx =>
                val strbAnd = Node(sbStrb.ref(idx).asBits & lmaskBits).asUInt
                sbValid.ref(idx) & (sbAddr.ref(idx) === wordAddr) & (strbAnd =/= 0.U(lanes))
            }
            val anyOverlap = overlaps.foldLeft(false.B: Referable[Bool])(_ | _)
            val youngestStrb: Referable[UInt] =
                muxCase(0.U(lanes), (sbDepth - 1 to 0 by -1).map(k => (overlaps(k), sbStrb.ref(ageIndices(k)))))
            val youngestData: Referable[UInt] =
                muxCase(0.U(width), (sbDepth - 1 to 0 by -1).map(k => (overlaps(k), sbData.ref(ageIndices(k)))))
            val covered = Node(youngestStrb.asBits & lmaskBits).asUInt === lmask
            val canForward = anyOverlap & covered
            val forward = active & !isStore & !isMmio & !tagBusy & canForward & !flushIn

            val pushStore = active & isStore & !isMmio & !full & !flushIn
            val takeMmioStore = active & isStore & isMmio & io.queue.irrevocable & empty & storeRoom
            val directLoad = active & !isStore & !tagBusy &
                (isMmio ? (io.queue.irrevocable & empty, !anyOverlap))

            val drainValid = sbValid.ref(sbHead) & sbCommitted.ref(sbHead) & storeRoom
            val takeLoad = directLoad & !full
            val takeDrain = drainValid & !takeLoad & !takeMmioStore
            val busWrite = takeDrain | takeMmioStore
            val loadFire = takeLoad & io.dbus.req.ready
            val mmioStoreFire = takeMmioStore & io.dbus.req.ready
            val drainFire = takeDrain & io.dbus.req.ready

            io.dbus.req.valid := takeLoad | busWrite
            io.dbus.req.bits.addr := takeDrain ? (sbAddr.ref(sbHead), wordAddr)
            io.dbus.req.bits.wdata := takeDrain ? (sbData.ref(sbHead), wdata)
            io.dbus.req.bits.wen := busWrite
            io.dbus.req.bits.wstrb := takeDrain ? (sbStrb.ref(sbHead), wstrb)
            io.dbus.req.bits.user := DbusUser.pack(busWrite ? (storeTag, loadTag))

            when(drainFire) {
                for i <- 0 until sbDepth do
                    when(sbHead === i.U(sbPtrW)) {
                        sbValid(i) := false.B
                        sbCommitted(i) := false.B
                    }
                sbHead := addWrap(sbHead, 1.U(sbPtrW), sbPtrW)
            }
            when(io.queue.commitStore.get) {
                for i <- 0 until sbDepth do when(sbCommit === i.U(sbPtrW)) { sbCommitted(i) := true.B }
                sbCommit := addWrap(sbCommit, 1.U(sbPtrW), sbPtrW)
            }
            when(pushStore) {
                for i <- 0 until sbDepth do
                    when(sbTail === i.U(sbPtrW)) {
                        sbValid(i) := true.B
                        sbCommitted(i) := false.B
                        sbAddr(i) := wordAddr
                        sbData(i) := wdata
                        sbStrb(i) := wstrb
                    }
                sbTail := addWrap(sbTail, 1.U(sbPtrW), sbPtrW)
            }
            sbRespValid := forward
            when(forward) {
                sbRespTag := loadTag
                sbRespData := youngestData
                sbRespOffset := offset
                sbRespOp := op
            }
            when(flushIn) {
                for i <- 0 until sbDepth do when(!sbCommitted.ref(i)) { sbValid(i) := false.B }
                sbTail := sbCommit
            }
            when(!io.resetN.asBool) {
                for i <- 0 until sbDepth do
                    sbValid(i) := false.B
                    sbCommitted(i) := false.B
            }

            Access(
                uopBusFire = loadFire | mmioStoreFire,
                busStoreFire = mmioStoreFire | drainFire,
                busLoadAllocate = loadFire,
                sbEmpty = empty & !sbRespValid,
                sbPush = pushStore,
                fwdHit = forward,
                response = ForwardedLoad(sbRespValid, sbRespTag, sbRespData, sbRespOffset, sbRespOp)
            )

        when(!uopValid | io.path.issue.first) { sent := false.B }
        when(access.uopBusFire) {
            curTag := tag
            sent := true.B
        }
        val busLoadAllocate = access.busLoadAllocate
        val busStoreFire = access.busStoreFire
        val tagAdvance = busLoadAllocate | access.fwdHit
        val fwd = access.response
        io.dbus.resp.ready := !fwd.valid
        val busRespFire = io.dbus.resp.valid & !fwd.valid
        val loadResponse = busRespFire & !isAck
        val storeAck = busRespFire & isAck

        // Allocation always advances, so only a simultaneous response can change the successor's busy bit.
        val successor = addWrap(nextTag, 1.U(DbusUser.loadBits), DbusUser.loadBits)
        val successorBusy = tagSelect.indices.map(i => tagSelect(i) & outstanding.ref((i + 1) % loadTags)).reduce(_ | _)
        val returned = Node(responseTag.asBits).bits(DbusUser.loadBits - 1, 0).asUInt
        when(tagAdvance) {
            nextTag := successor
            tagBusy := successorBusy & !(loadResponse & (returned === successor))
        }.otherwise {
            tagBusy := tagBusy & !(loadResponse & (returned === nextTag))
        }
        val remaining = tagSelect.indices.map { index =>
            val released = loadResponse & (returned === index.U(DbusUser.loadBits))
            when(released) { outstanding(index) := false.B }
            when(busLoadAllocate & tagSelect(index)) { outstanding(index) := true.B }
            when(!io.resetN.asBool) { outstanding(index) := false.B }
            outstanding.ref(index) & !released
        }
        // A new allocation wins even if its tag returns on this edge. Keep it out of the tag reduction.
        pendingLoads := busLoadAllocate | remaining.reduce(_ | _)
        io.drained := !pendingLoads & (pendingStores === 0.U(countWidth)) & access.sbEmpty

        val one = 1.U(countWidth)
        when(busStoreFire & !storeAck) { pendingStores := addWrap(pendingStores, one, countWidth) }
        when(storeAck & !busStoreFire) { pendingStores := subWrap(pendingStores, one, countWidth) }

        io.path.slotRelease := access.uopBusFire | access.sbPush | access.fwdHit
        io.queue.reqTag := reqTag
        io.queue.offset.foreach(_ := offset)
        io.queue.storePush.foreach(_ := access.sbPush)
        io.queue.resp.valid := fwd.valid | loadResponse
        io.queue.resp.bits.tag := fwd.valid ? (fwd.tag, responseTag)
        val respWord = fwd.valid ? (fwd.data, io.dbus.resp.bits.data)

        if parameter.mem.lsuFormatInLsu && parameter.lsqDepth > 0 then
            val metaDepth = parameter.lsqDepth
            val metaValid = Reg(Vec(metaDepth, Bool()))
            val metaTag = Reg(Vec(metaDepth, UInt(DbusUser.tagWidth)))
            val metaOffset = Reg(Vec(metaDepth, UInt(offsetWidth)))
            val metaOp = Reg(Vec(metaDepth, UInt(lsuOps.width)))
            val metaHits = (0 until metaDepth).map(i => metaValid.ref(i) & (metaTag.ref(i) === responseTag))
            val busOffset: Referable[UInt] =
                muxCase(0.U(offsetWidth), (0 until metaDepth).map(i => (metaHits(i), metaOffset.ref(i))))
            val busOp: Referable[UInt] =
                muxCase(0.U(lsuOps.width), (0 until metaDepth).map(i => (metaHits(i), metaOp.ref(i))))
            val released = metaHits.map(hit => loadResponse & hit)
            val free = released.indices.map(i => !metaValid.ref(i) | released(i))
            val noneFree = !free.reduce(_ | _)
            for i <- 0 until metaDepth do
                // A free payload is invisible until allocation. Slot zero is also the full-table fallback.
                val selected =
                    if i == 0 then free.head | (noneFree & busLoadAllocate)
                    else free(i) & !free.take(i).reduce(_ | _)
                when(released(i)) { metaValid(i) := false.B }
                when(busLoadAllocate & selected) { metaValid(i) := true.B }
                when(selected) {
                    metaTag(i) := loadTag
                    metaOffset(i) := offset
                    metaOp(i) := op
                }
                when(flushIn | !io.resetN.asBool) { metaValid(i) := false.B }
            val fmtOffset = fwd.valid ? (fwd.offset, busOffset)
            val fmtOp = fwd.valid ? (fwd.op, busOp)
            io.queue.resp.bits.data := LsuData.loadWord(width, respWord, fmtOffset, fmtOp, lsuOps).asUInt
        else io.queue.resp.bits.data := respWord

        if sbDepth > 0 then
            io.path.done := (access.uopBusFire & isStore) | access.sbPush
            io.path.result.data := 0.U(width)
        else if parameter.lsqDepth > 0 then
            // Queued loads leave at request acceptance and return exclusively through queue.resp.
            io.path.done := busStoreFire
            io.path.result.data := 0.U(width)
        else
            val hit = loadResponse & uopValid & waiting & (responseTag === reqTag)
            val loadData = LsuData.loadWord(width, io.dbus.resp.bits.data, offset, op, lsuOps)
            io.path.done := (access.uopBusFire & isStore) | hit
            io.path.result.data := isStore ? (0.U(width), loadData.asUInt)
        io.path.result.next_pc := lsuIn.nextPc
        io.path.result.csr_type := CsrType.None.lit.U(CsrType.width)
        io.path.result.csr_data := 0.U(width)
        io.path.result.is_mmio := isMmio
        io.path.result.is_mret := false.B
