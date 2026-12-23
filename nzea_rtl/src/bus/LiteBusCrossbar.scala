package nzea_rtl.bus

import java.lang.foreign.Arena

import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

/** A crossbar the caller describes with an [[AddressMap]] instead of a port count and a positional range list.
  *
  * The map is the one source: the port count, the address decode and the caller's named lookup all derive from it, so
  * adding a slave is one entry in the map rather than an edit in three lists kept in step by hand. `addrWidth` /
  * `dataWidth` are common to both sides; the fabric's `userWidth` / `idWidth` are the map's widest, and a master that
  * speaks a narrower payload is adapted by its owner.
  *
  * A master may hold `outstanding` requests in the fabric at once, so the fabric pipelines: a granted request is handed
  * to the slave the same cycle, and the slave is fed again as soon as it is ready instead of waiting for the previous
  * answer to come back. That is what keeps the fabric's bandwidth off its latency — one cycle per transaction once the
  * pipe is full, not one per round trip. A slave is assumed to answer in order; its answers are routed to their owners
  * through a per-slave [[ShiftFifo]] of owner ids.
  *
  * Each accepted request reserves a reply slot. A fetch can bypass an empty reply FIFO because it has only one
  * outstanding target and the core buffers its responses. A stalled fetch is captured, not replayed by the slave. Data
  * replies stay registered: otherwise arbitration would be on the execution path. A decode miss returns zero through
  * the FIFO, never combinationally from the request. A data miss waits if an older reply for that master needs the
  * FIFO's single write port. A hit can still transfer alongside the reply.
  */
case class LiteBusCrossbarParameter(map: AddressMap, addrWidth: Int, dataWidth: Int, outstanding: Int)
    extends Parameter:
    require(addrWidth >= 1, s"addrWidth must be >= 1, got $addrWidth")
    require(dataWidth >= 1, s"dataWidth must be >= 1, got $dataWidth")
    require(outstanding >= 1, s"outstanding must be >= 1, got $outstanding")

    require(
        map.slaves.forall(_.outstanding <= outstanding),
        s"a slave's outstanding must not exceed the crossbar's $outstanding, got ${map.slaves.map(_.outstanding)}"
    )

given upickle.default.ReadWriter[LiteBusCrossbarParameter] = upickle.default.macroRW

class LiteBusCrossbarLayers(parameter: LiteBusCrossbarParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class LiteBusCrossbarIO(parameter: LiteBusCrossbarParameter) extends HWBundle(parameter):
    private val map = parameter.map
    private val bus = new LiteBusRW(parameter.addrWidth, parameter.dataWidth, map.userWidth, map.idWidth)

    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())

    /** Master ports, in map order: the crossbar is the slave side, so the bundle is flipped. */
    val ins: BundleField[Vec[LiteBusRW]] = Flipped(Vec(map.masters.size, bus))

    /** Slave ports, in map order: the crossbar is the master side. */
    val outs: BundleField[Vec[LiteBusRW]] = Aligned(Vec(map.slaves.size, bus))

class LiteBusCrossbarProbe(parameter: LiteBusCrossbarParameter)
    extends DVBundle[LiteBusCrossbarParameter, LiteBusCrossbarLayers](parameter)

@generator
object LiteBusCrossbar
    extends Generator[LiteBusCrossbarParameter, LiteBusCrossbarLayers, LiteBusCrossbarIO, LiteBusCrossbarProbe]:
    override def moduleName(parameter: LiteBusCrossbarParameter): String = "LiteBusCrossbar"

    private def canAccess(master: MasterPort, slave: SlavePort): Boolean = !master.fetch || !slave.kind.isDevice

    /** Which slave each master's address lands in — one row per master, one column per slave. */
    private def decode(map: AddressMap, aw: Int, master: Seq[Ref[LiteBusRW]])(using
        Arena,
        Context,
        Block,
        TypeImpl,
        sourcecode.File,
        sourcecode.Line,
        sourcecode.Name.Machine,
        InstanceContext
    ): Seq[Seq[Node[Bool]]] =
        (0 until master.size).map { mm =>
            val addr = master(mm).req.bits.addr
            (0 until map.slaves.size).map { ss =>
                val port = map.slaves(ss)
                if !canAccess(map.masters(mm), port) then Node(false.B)
                else
                    val r = port.range
                    val low = (r.size - 1).bitLength
                    val span = BigInt(1) << low
                    val limit = BigInt(1) << aw
                    if r.endExclusive <= limit && (r.base & (span - 1)) == 0 then
                        val bits = Node(addr.asBits)
                        val prefix =
                            if low == aw then Node(true.B)
                            else bits.bits(aw - 1, low).asUInt === (r.base >> low).U(aw - low)
                        if r.size == span then prefix
                        else prefix & (bits.bits(low - 1, 0).asUInt < r.size.U(low))
                    else
                        val baseHit = addr >= r.base.U(aw)
                        val endHit = if r.endExclusive == limit then true.B else addr < r.endExclusive.U(aw)
                        baseHit & endHit
            }
        }

    def architecture(parameter: LiteBusCrossbarParameter) =
        val io = summon[Interface[LiteBusCrossbarIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val map = parameter.map
        val m = map.masters.size
        val s = map.slaves.size
        val aw = parameter.addrWidth
        val dw = parameter.dataWidth
        val uw = map.userWidth
        val iw = map.idWidth
        val mIdxW = log2Ceil(m.max(2))
        val depth = parameter.outstanding
        val cntW = log2Ceil(depth + 1)
        val master = (0 until m).map(i => io.ins.ref(i))
        val slave = (0 until s).map(i => io.outs.ref(i))

        // Per slave: the queue of owners, oldest first — what routes an in-order answer back to the master that asked.
        // Its count is the slave's outstanding, so no second counter is kept.
        val owns = Seq.tabulate(s)(_ => new ShiftFifo(depth, Seq(mIdxW)))
        val rr = Seq.tabulate(s)(_ => RegInit(0.U(mIdxW)))

        // Per master: how many requests it has in the fabric, and the FIFO of answers it has not taken yet.
        val mOcc = Seq.tabulate(m)(_ => RegInit(0.U(cntW)))
        val answers = Seq.tabulate(m)(_ => new ShiftFifo(depth, Seq(dw, uw, iw)))

        val hits = decode(map, aw, master)
        val hasHit = hits.map(_.reduce(_ | _))

        // A full slave or a full master is not a candidate: it could not take the request or hold the answer.
        def slaveFull(ss: Int): Referable[Bool] = owns(ss).full
        def masterFull(mm: Int): Node[Bool] = mOcc(mm) === depth.U(cntW)

        // Fetch tags identify epochs, not individual PCs. A faster target (including a decode miss) must not
        // overtake a pending fetch. Answers already in the master's FIFO cannot be overtaken.
        val canSwitch = map.masters.indices.map { mm =>
            if map.masters(mm).fetch then mOcc(mm) === answers(mm).count else true.B
        }
        val fetchBanks = map.slaves.indices.filter(ss => !map.slaves(ss).kind.isDevice)
        val eligible = hits.zipWithIndex.map { (row, mm) =>
            if !map.masters(mm).fetch || fetchBanks.sizeIs <= 1 then row
            else
                row.map { hit =>
                    val selected = RegInit(false.B)
                    when(master(mm).req.fire) { selected := hit }
                    hit & (canSwitch(mm) | selected)
                }
        }

        val sources = map.slaves.map(port => map.masters.indices.filter(mm => canAccess(map.masters(mm), port)))
        val slaveWants = (0 until s).map(ss => slave(ss).resp.valid & owns(ss).nonEmpty)
        val fromSlave = map.masters.indices.map { mm =>
            val fetch = map.masters(mm).fetch
            val wants = map.slaves.indices.map { ss =>
                if !sources(ss).contains(mm) then Node(false.B)
                else if sources(ss).sizeIs == 1 then slaveWants(ss)
                else slaveWants(ss) & (owns(ss).head(0) === mm.U(mIdxW))
            }
            if fetch then wants else Arbiter.lowest(wants)
        }
        val resp = map.slaves.indices.map(ss => fromSlave.map(_(ss)).reduce(_ | _))

        // Per-slave arbitration: candidates are masters that hit it and are free, granted round-robin from the pointer.
        val cand = (0 until s).map { ss =>
            (0 until m).map(mm => master(mm).req.valid & eligible(mm)(ss) & !slaveFull(ss) & !masterFull(mm))
        }
        val grantOH = Arbiter.grants(cand, rr, mIdxW)
        val grantValid = grantOH.map(_.reduce(_ | _))
        val grantIdx = grantOH.map(oh => Arbiter.index(oh, mIdxW))

        // The granted request goes straight to the slave, and the master holds until the slave takes it — so a slave that
        // is ready every cycle is fed every cycle, and the pointer advances only on a real transfer.
        val send = (0 until s).map(ss => grantValid(ss) & slave(ss).req.ready)
        for ss <- 0 until s do
            slave(ss).req.valid := grantValid(ss)
            // A sole source needs no data select. Masking it by the grant serializes fabric and device decode.
            if sources(ss).sizeIs == 1 then slave(ss).req.bits :<= master(sources(ss).head).req.bits
            else
                val sel = Arbiter.bits(grantOH(ss))
                slave(ss).req.bits.addr := mux1H(sel, master.map(_.req.bits.addr), aw)
                slave(ss).req.bits.wdata := mux1H(sel, master.map(_.req.bits.wdata), dw)
                slave(ss).req.bits.wen := mux1H(sel, master.map(_.req.bits.wen))
                slave(ss).req.bits.wstrb := mux1H(sel, master.map(_.req.bits.wstrb), dw / 8)
                slave(ss).req.bits.user := mux1H(sel, master.map(_.req.bits.user), uw)
                slave(ss).req.bits.id := mux1H(sel, master.map(_.req.bits.id), iw)
            when(send(ss)) {
                rr(ss) := (grantIdx(ss) === (m - 1).U(mIdxW)) ? (0.U(mIdxW), addWrap(grantIdx(ss), 1.U(mIdxW), mIdxW))
            }
            owns(ss).update(send(ss), resp(ss), Seq(grantIdx(ss)))
            slave(ss).resp.ready := resp(ss)

        // A master's readiness: the slave it was granted to took it, or its address missed and the miss is taken now.
        val accepted = (0 until m).map { mm =>
            (0 until s).map(ss => grantOH(ss)(mm) & slave(ss).req.ready).reduce(_ | _)
        }
        for mm <- 0 until m do
            val fetch = map.masters(mm).fetch
            val arrived = fromSlave(mm).reduce(_ | _)
            val missReady = if fetch then canSwitch(mm) else !arrived
            val miss = master(mm).req.valid & !hasHit(mm) & !masterFull(mm) & missReady
            val granted = accepted(mm) | miss
            master(mm).req.ready := granted
            val out = master(mm).resp
            val fifo = answers(mm)
            val head = fifo.nonEmpty
            out.valid := (if fetch then head | arrived else head)
            val pop = head & out.ready
            val push = miss | (if fetch then arrived & (head | !out.ready) else arrived)
            mOcc(mm) := subWrap(
                addWrap(mOcc(mm), granted ? (1.U(cntW), 0.U(cntW)), cntW),
                out.fire ? (1.U(cntW), 0.U(cntW)),
                cntW
            )

            val sel = Arbiter.bits(fromSlave(mm))
            val pushData = arrived ? (mux1H(sel, slave.map(_.resp.bits.data), dw), 0.U(dw))
            val pushUser = arrived ? (mux1H(sel, slave.map(_.resp.bits.user), uw), master(mm).req.bits.user)
            val pushId = arrived ? (mux1H(sel, slave.map(_.resp.bits.id), iw), master(mm).req.bits.id)
            fifo.update(push, pop, Seq(pushData, pushUser, pushId))

            def payload(index: Int, live: Referable[UInt]): Referable[UInt] =
                if fetch then head ? (fifo.head(index), live) else fifo.head(index)
            // Misses only enter the FIFO. For a single bank, ownership qualifies valid, not the live payload.
            val (liveData, liveUser, liveId) =
                if fetch && fetchBanks.sizeIs == 1 then
                    val reply = slave(fetchBanks.head).resp.bits
                    (reply.data, reply.user, reply.id)
                else (pushData, pushUser, pushId)
            out.bits.data := payload(0, liveData)
            out.bits.user := payload(1, liveUser)
            out.bits.id := payload(2, liveId)

/** Named ports of a crossbar: the address map turns a name into the position, so no caller counts an index. */
extension (io: Interface[LiteBusCrossbarIO])

    def in(map: AddressMap, name: String)(using
        Arena,
        Context,
        Block,
        TypeImpl,
        sourcecode.File,
        sourcecode.Line,
        sourcecode.Name.Machine,
        InstanceContext
    ): Ref[LiteBusRW] = io.ins.ref(map.masterIndex(name))

    def out(map: AddressMap, name: String)(using
        Arena,
        Context,
        Block,
        TypeImpl,
        sourcecode.File,
        sourcecode.Line,
        sourcecode.Name.Machine,
        InstanceContext
    ): Ref[LiteBusRW] = io.outs.ref(map.slaveIndex(name))
