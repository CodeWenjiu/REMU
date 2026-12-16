package nzea_core.back.mem

import java.lang.foreign.Arena

import me.jiuyang.stdlib.{Valid, ValidIO}
import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.CoreConfig
import nzea_core.back.{viewOf, ExecSlot, FuView, MemFace, QueueFace}
import nzea_core.isa.{CsrType, Isa}
import nzea_rtl.bus.LiteBusRW
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

/** One `base:size` window, hex, of the platform's device map (e.g. `0x10000000:0x1000`): an address the platform
  * answers outside memory, which commit traces mark as MMIO.
  */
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

case class MemPathParameter(isa: Isa, defaultPc: Long, mmioRanges: Seq[String]) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)
    val windows: Seq[(BigInt, BigInt)] = mmioRanges.map(MmioWindow.parse)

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

    /** The pool's first three slots — the form places the address base, its offset and the store data there. */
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
    val queue = Flipped(new QueueFace(parameter.config))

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

        val addr = prefixAdder(lsuIn.base, lsuIn.offset, false.B, width)
        val addrBits: Node[Bits] = Node(addr.asBits)
        // One bus word is `lanes` bytes (four at xlen 32, eight at xlen 64), and the low address bits are the offset inside
        // it: the request carries the word address, the path selects inside the word with the offset it holds.
        val lanes = width / 8
        val offsetWidth = log2Ceil(lanes)
        val offset: Node[UInt] = addrBits.bits(offsetWidth - 1, 0).asUInt

        /** One op's byte strobe: a store lights the lanes it writes, everything else reads. The strobe is selected by
          * the offset bits — a constant mask per data position, one per access size — and a wider access than a lane is
          * aligned by the ISA, so its mask sits at the offset's own alignment.
          */
        def writeStrobe() =
            val byteStrb: Referable[UInt] = muxTree(offset, (0 until lanes).map(i => (BigInt(1) << i).U(lanes)))
            val halfStrb: Referable[UInt] = muxTree(offset, (0 until lanes).map(i => (BigInt(3) << (i & ~1)).U(lanes)))
            val wordStrb: Referable[UInt] =
                muxTree(offset, (0 until lanes).map(i => (BigInt(0xf) << (i & ~3)).U(lanes)))
            val doubleStrb: Referable[UInt] = ((BigInt(1) << lanes) - 1).U(lanes)
            val zeroStrb: Referable[UInt] = BigInt(0).U(lanes)
            def strobe(v: LsuOp): Referable[UInt] = v match
                case LsuOp.SB                                                                      => byteStrb
                case LsuOp.SH                                                                      => halfStrb
                case LsuOp.SW                                                                      => wordStrb
                case LsuOp.SD                                                                      => doubleStrb
                case LsuOp.LB | LsuOp.LH | LsuOp.LW | LsuOp.LBU | LsuOp.LHU | LsuOp.LWU | LsuOp.LD => zeroStrb
            mux1H(op, lsuOps.variants.map(strobe), lanes)

        /** The store data, shifted into the addressed lane by the same offset bits. */
        def storeWord() =
            val storeData: Node[Bits] = Node(lsuIn.storeData.asBits)
            muxTree(offset, (0 until lanes).map(i => (storeData << (i * 8)).bits(width - 1, 0)))

        val blocks = parameter.windows.flatMap(MmioWindow.blocks)
        val isMmio = blocks.foldLeft(false.B: Referable[Bool]): (acc, block) =>
            val (base, low) = block
            if low >= width then true.B
            else acc | sumMatches(lsuIn.base, lsuIn.offset, base.U(width), width, low)

        val responseTag = DbusUser.tagOf(io.dbus.resp.bits.user)
        val isAck = Node(responseTag.asBits).bit(DbusUser.loadBits)
        val loadResponse = io.dbus.resp.valid & !isAck
        val storeAck = io.dbus.resp.valid & isAck
        val countWidth = log2Ceil(maxStores + 1)
        val pendingStores = RegInit(0.U(countWidth))
        val storeRoom = pendingStores < maxStores.U(countWidth)

        // A squash can discard a queue entry but cannot cancel its request. Keep the tag busy until the bus replies.
        val loadTags = 1 << DbusUser.loadBits
        val outstanding = Reg(Vec(loadTags, Bool()))
        val pendingLoads = (0 until loadTags).foldLeft(false.B: Referable[Bool])((busy, i) => busy | outstanding(i))
        io.drained := !pendingLoads & (pendingStores === 0.U(countWidth))
        val nextTag = RegInit(0.U(DbusUser.loadBits))
        def holdRequest(wdata: Referable[UInt], wstrb: Referable[UInt]) =
            val canIssue = io.queue.canAccept & !io.queue.flushRisk
            val sent = RegInit(false.B)
            val curTag = Reg(UInt(DbusUser.tagWidth))
            val waiting = sent & !io.path.issue.first
            val active = uopValid & !waiting & canIssue
            val store = active & isStore & io.queue.irrevocable & storeRoom
            val load = active & !isStore & !outstanding.ref(nextTag) & (io.queue.irrevocable | !isMmio)
            val asking = store | load
            val fire: Node[Bool] = asking & io.dbus.req.ready
            val tag = isStore ? (DbusUser.storeTag.U(DbusUser.tagWidth), nextTag.asBits.pad(DbusUser.tagWidth).asUInt)
            val reqTag: Node[UInt] = waiting ? (curTag, tag)
            when(!uopValid | io.path.issue.first) { sent := false.B }
            when(fire) {
                curTag := tag
                sent := true.B
            }
            val allocate = load & io.dbus.req.ready
            when(allocate) { nextTag := addWrap(nextTag, 1.U(DbusUser.loadBits), DbusUser.loadBits) }
            for index <- 0 until loadTags do
                when(loadResponse & (responseTag === index.U(DbusUser.tagWidth))) { outstanding(index) := false.B }
                when(allocate & (nextTag === index.U(DbusUser.loadBits))) { outstanding(index) := true.B }
                when(!io.resetN.asBool) { outstanding(index) := false.B }

            io.dbus.req.valid := asking
            io.dbus.req.bits.addr := (addrBits.bits(width - 1, offsetWidth) ## 0.B(offsetWidth)).asUInt
            io.dbus.req.bits.wdata := wdata
            io.dbus.req.bits.wen := isStore
            io.dbus.req.bits.wstrb := wstrb
            io.dbus.req.bits.user := DbusUser.pack(reqTag)
            io.dbus.req.bits.id := 0.U(busIdWidth)
            (reqTag, fire, waiting, store & io.dbus.req.ready)

        val wstrb = writeStrobe()
        val wdata = storeWord()
        val (reqTag, reqFire, waiting, storeFire) = holdRequest(wdata.asUInt, wstrb)
        io.dbus.resp.ready := true.B
        val one = 1.U(countWidth)
        when(storeFire & !storeAck) { pendingStores := addWrap(pendingStores, one, countWidth) }
        when(storeAck & !storeFire) { pendingStores := subWrap(pendingStores, one, countWidth) }

        io.path.slotRelease := reqFire
        io.queue.reqTag := reqTag
        io.queue.offset := offset
        io.queue.resp.valid := loadResponse
        io.queue.resp.bits.tag := responseTag
        io.queue.resp.bits.data := io.dbus.resp.bits.data

        val hit = loadResponse & uopValid & waiting & (responseTag === reqTag)

        val loadData = LsuData.loadWord(width, io.dbus.resp.bits.data, offset, op, lsuOps)

        def result(): Unit =
            io.path.done := storeFire | hit
            io.path.result.data := (isStore ? (0.U(width), loadData.asUInt))
            io.path.result.next_pc := lsuIn.nextPc
            io.path.result.csr_type := CsrType.None.lit.U(CsrType.width)
            io.path.result.csr_data := 0.U(width)
            io.path.result.is_mmio := isMmio
            io.path.result.is_mret := false.B

        result()
