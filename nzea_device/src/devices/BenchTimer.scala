package nzea_device.devices

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_rtl.RtlFlow
import nzea_rtl.bus.{BusRegions, LiteBusRW}
import nzea_rtl.stat.{StatBox, StatScope}
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

/** The benchmark step timer: a normal bus device whose only job is to timestamp the two stores a workload puts around
  * its measured region.
  *
  * The window holds a control register and the aggregates the harness reads afterwards:
  *
  * {{{
  *   +0x0  write  START: begin a new interval
  *   +0x4  write  STOP:  latch the interval and fold it into the aggregates
  *   +0x8  read   steps
  *   +0xc  read   last interval, in cycles
  *   +0x10 read   max interval
  *   +0x14 read   min interval
  *   +0x18 read   sum of the intervals
  * }}}
  *
  * The MMIO registers are real hardware in both flows. Flows with counters also mirror the aggregates into `stat_*`
  * counters and record a histogram for the simulator. There is no DPI call.
  *
  * The per-step distribution is a 32-bucket logarithmic histogram: bucket `i` counts the measured steps whose interval
  * lies in `[2^i, 2^(i+1))` cycles, and the last bucket also holds everything at or above `2^31`. Each bucket is an
  * ordinary counter named `stat_..._bucket_NN`, so a host reads the whole distribution the same way it reads the
  * aggregates; a median or p99 is then computed off the counters, at the resolution the buckets give.
  *
  * The interval is the number of cycles between the two stores as the device sees them. Both stores travel the same bus
  * path, so their equal latency cancels. START seeds the interval with one: a STOP on the next cycle must record one
  * without putting an increment ahead of the comparison and sum. The first pair after reset is dropped as warmup.
  */
case class BenchTimerParameter(
    addrWidth: Int,
    dataWidth: Int,
    userWidth: Int,
    idWidth: Int,
    base: Long,
    size: Long,
    stats: StatScope,
    flow: RtlFlow
) extends Parameter:
    require(addrWidth >= 1, s"addrWidth must be >= 1, got $addrWidth")
    require(dataWidth >= 1, s"dataWidth must be >= 1, got $dataWidth")
    require(userWidth >= 1, s"userWidth must be >= 1, got $userWidth")
    require(idWidth >= 1, s"idWidth must be >= 1, got $idWidth")
    require(size >= 0x1c, s"size must hold the six registers, got $size")

given upickle.default.ReadWriter[BenchTimerParameter] = upickle.default.macroRW

class BenchTimerLayers(parameter: BenchTimerParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class BenchTimerIO(parameter: BenchTimerParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())
    val bus = Flipped(new LiteBusRW(parameter.addrWidth, parameter.dataWidth, parameter.userWidth, parameter.idWidth))

class BenchTimerProbe(parameter: BenchTimerParameter) extends DVBundle[BenchTimerParameter, BenchTimerLayers](parameter)

@generator
object BenchTimer extends Generator[BenchTimerParameter, BenchTimerLayers, BenchTimerIO, BenchTimerProbe]:
    override def moduleName(parameter: BenchTimerParameter): String = "BenchTimer"

    val Buckets: Int = 32

    private def bucketDoc(index: Int): String =
        val lower = BigInt(1) << index
        if index == Buckets - 1 then s"measured steps of $lower cycles or more"
        else s"measured steps of $lower to ${(BigInt(1) << (index + 1)) - 1} cycles"

    def architecture(parameter: BenchTimerParameter) =
        val io = summon[Interface[BenchTimerIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val width = parameter.dataWidth
        val wide = StatBox.Width

        val running = RegInit(false.B)
        val seed = RegInit(false.B)
        val warm = RegInit(true.B)
        val counter = RegInit(1.U(wide))
        val interval = seed ? (1.U(wide), counter)
        val steps = RegInit(0.U(wide))
        val last = RegInit(0.U(wide))
        val maxCycles = RegInit(0.U(wide))
        val minCycles = RegInit(((BigInt(1) << wide) - 1).U(wide))
        val sum = RegInit(0.U(wide))

        val respValid = RegInit(false.B)
        val respWrite = RegInit(false.B)
        val respData = RegInit(0.U(width))
        val respUser = RegInit(0.U(parameter.userWidth))
        val respId = RegInit(0.U(parameter.idWidth))

        io.bus.req.ready := (!respValid | io.bus.resp.ready) & io.resetN.asBool
        val fire = io.bus.req.valid & io.bus.req.ready
        val offset = subWrap(io.bus.req.bits.addr, BigInt(parameter.base).U(parameter.addrWidth), parameter.addrWidth)
        val isWrite = io.bus.req.bits.wen
        def writeAt(offset: Int): Node[Bool] =
            dontTouch(isWrite & (io.bus.req.bits.addr === (BigInt(parameter.base) + offset).U(parameter.addrWidth)))
        val start = fire & writeAt(0)
        val stopWrite = writeAt(4)
        val stop = fire & stopWrite
        val measured = fire & dontTouch(stopWrite & !warm)
        val raiseMax = seed ? (maxCycles === 0.U(wide), counter > maxCycles)
        val lowerMin = seed ? (minCycles > 1.U(wide), counter < minCycles)

        seed := start
        when(running | seed) {
            counter := addWrap(interval, 1.U(wide), wide)
        }

        when(start) {
            running := true.B
        }

        when(stop) {
            running := false.B
            warm := false.B
        }
        when(measured) {
            last := interval
            steps := addWrap(steps, 1.U(wide), wide)
            sum := addWrap(sum, interval, wide)
            when(raiseMax) { maxCycles := interval }
            when(lowerMin) { minCycles := interval }
        }

        val index = Node(offset.asBits).bits(4, 2).asUInt
        val readFull = muxTree(
            index,
            Seq(0.U(wide), 0.U(wide), steps, last, maxCycles, minCycles, sum, 0.U(wide))
        )
        val readData = Node(readFull.asBits).bits(width - 1, 0).asUInt

        when(fire) {
            respValid := true.B
            respWrite := isWrite
            respData := readData
            respUser := io.bus.req.bits.user
            respId := io.bus.req.bits.id
        }.otherwise {
            when(respValid & io.bus.resp.ready) {
                respValid := false.B
            }
        }

        io.bus.resp.valid := respValid
        io.bus.resp.bits.data := respWrite ? (0.U(width), respData)
        io.bus.resp.bits.user := respUser
        io.bus.resp.bits.id := respId

        if parameter.flow.counters then
            val stats = parameter.stats
            val countBucket = (0 until Buckets).foldLeft[Referable[UInt]](0.U(5)): (acc, index) =>
                (counter >= (BigInt(1) << index).U(wide)) ? (index.U(5), acc)
            val bucket = seed ? (0.U(5), countBucket)

            val stepsStat = stats.stat("steps", BusRegions.Bus, "control steps the timer recorded")
            stepsStat.set(true.B, steps)
            val lastStat = stats.stat("last", BusRegions.Bus, "last control step, in cycles")
            lastStat.set(true.B, last)
            val maxStat = stats.stat("max", BusRegions.Bus, "longest control step, in cycles")
            maxStat.set(true.B, maxCycles)
            val minStat = stats.stat("min", BusRegions.Bus, "shortest control step, in cycles")
            minStat.set(true.B, minCycles)
            val sumStat = stats.stat("sum", BusRegions.Bus, "sum of the recorded control steps, in cycles")
            sumStat.set(true.B, sum)

            val bucket00 = stats.stat("bucket_00", BusRegions.Bus, bucketDoc(0))
            val bucket01 = stats.stat("bucket_01", BusRegions.Bus, bucketDoc(1))
            val bucket02 = stats.stat("bucket_02", BusRegions.Bus, bucketDoc(2))
            val bucket03 = stats.stat("bucket_03", BusRegions.Bus, bucketDoc(3))
            val bucket04 = stats.stat("bucket_04", BusRegions.Bus, bucketDoc(4))
            val bucket05 = stats.stat("bucket_05", BusRegions.Bus, bucketDoc(5))
            val bucket06 = stats.stat("bucket_06", BusRegions.Bus, bucketDoc(6))
            val bucket07 = stats.stat("bucket_07", BusRegions.Bus, bucketDoc(7))
            val bucket08 = stats.stat("bucket_08", BusRegions.Bus, bucketDoc(8))
            val bucket09 = stats.stat("bucket_09", BusRegions.Bus, bucketDoc(9))
            val bucket10 = stats.stat("bucket_10", BusRegions.Bus, bucketDoc(10))
            val bucket11 = stats.stat("bucket_11", BusRegions.Bus, bucketDoc(11))
            val bucket12 = stats.stat("bucket_12", BusRegions.Bus, bucketDoc(12))
            val bucket13 = stats.stat("bucket_13", BusRegions.Bus, bucketDoc(13))
            val bucket14 = stats.stat("bucket_14", BusRegions.Bus, bucketDoc(14))
            val bucket15 = stats.stat("bucket_15", BusRegions.Bus, bucketDoc(15))
            val bucket16 = stats.stat("bucket_16", BusRegions.Bus, bucketDoc(16))
            val bucket17 = stats.stat("bucket_17", BusRegions.Bus, bucketDoc(17))
            val bucket18 = stats.stat("bucket_18", BusRegions.Bus, bucketDoc(18))
            val bucket19 = stats.stat("bucket_19", BusRegions.Bus, bucketDoc(19))
            val bucket20 = stats.stat("bucket_20", BusRegions.Bus, bucketDoc(20))
            val bucket21 = stats.stat("bucket_21", BusRegions.Bus, bucketDoc(21))
            val bucket22 = stats.stat("bucket_22", BusRegions.Bus, bucketDoc(22))
            val bucket23 = stats.stat("bucket_23", BusRegions.Bus, bucketDoc(23))
            val bucket24 = stats.stat("bucket_24", BusRegions.Bus, bucketDoc(24))
            val bucket25 = stats.stat("bucket_25", BusRegions.Bus, bucketDoc(25))
            val bucket26 = stats.stat("bucket_26", BusRegions.Bus, bucketDoc(26))
            val bucket27 = stats.stat("bucket_27", BusRegions.Bus, bucketDoc(27))
            val bucket28 = stats.stat("bucket_28", BusRegions.Bus, bucketDoc(28))
            val bucket29 = stats.stat("bucket_29", BusRegions.Bus, bucketDoc(29))
            val bucket30 = stats.stat("bucket_30", BusRegions.Bus, bucketDoc(30))
            val bucket31 = stats.stat("bucket_31", BusRegions.Bus, bucketDoc(31))
            Seq(
                bucket00,
                bucket01,
                bucket02,
                bucket03,
                bucket04,
                bucket05,
                bucket06,
                bucket07,
                bucket08,
                bucket09,
                bucket10,
                bucket11,
                bucket12,
                bucket13,
                bucket14,
                bucket15,
                bucket16,
                bucket17,
                bucket18,
                bucket19,
                bucket20,
                bucket21,
                bucket22,
                bucket23,
                bucket24,
                bucket25,
                bucket26,
                bucket27,
                bucket28,
                bucket29,
                bucket30,
                bucket31
            ).zipWithIndex.foreach: (handle, index) =>
                handle.set(measured & (bucket === index.U(5)), addWrap(handle.value, 1.U(wide), wide))
