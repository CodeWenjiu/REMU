package nzea_device.devices

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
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
  *   +0x0  write  START: the running counter clears and runs
  *   +0x4  write  STOP:  latch the interval and fold it into the aggregates
  *   +0x8  read   steps
  *   +0xc  read   last interval, in cycles
  *   +0x10 read   max interval
  *   +0x14 read   min interval
  *   +0x18 read   sum of the intervals
  * }}}
  *
  * It is real hardware in both flows and asks the simulator for nothing: the aggregates are declared as ordinary
  * `stat_*` counters, so a host reads them exactly as it reads any other counter. There is no DPI call.
  *
  * The interval is the number of cycles between the two stores as the device sees them. Both stores travel the same bus
  * path, so their equal latency cancels; `last` is one more than the register's value because the start cycle itself
  * counts. The first pair after reset is warmup and is dropped from the aggregates.
  */
case class BenchTimerParameter(
    addrWidth: Int,
    dataWidth: Int,
    userWidth: Int,
    idWidth: Int,
    base: Long,
    size: Long,
    stats: StatScope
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

    def architecture(parameter: BenchTimerParameter) =
        val io = summon[Interface[BenchTimerIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val width = parameter.dataWidth
        val wide = StatBox.Width

        val running = RegInit(false.B)
        val warm = RegInit(true.B)
        val count = RegInit(0.U(wide))
        val steps = RegInit(0.U(wide))
        val last = RegInit(0.U(wide))
        val maxCycles = RegInit(0.U(wide))
        val minCycles = RegInit(((BigInt(1) << wide) - 1).U(wide))
        val sum = RegInit(0.U(wide))

        val respValid = RegInit(false.B)
        val respData = RegInit(0.U(width))
        val respUser = RegInit(0.U(parameter.userWidth))
        val respId = RegInit(0.U(parameter.idWidth))

        io.bus.req.ready := (!respValid | io.bus.resp.ready) & io.resetN.asBool
        val fire = io.bus.req.valid & io.bus.req.ready
        val offset = subWrap(io.bus.req.bits.addr, BigInt(parameter.base).U(parameter.addrWidth), parameter.addrWidth)
        val isWrite = io.bus.req.bits.wen

        when(running) {
            count := addWrap(count, 1.U(wide), wide)
        }

        when(fire & isWrite) {
            when(offset === 0.U(parameter.addrWidth)) {
                running := true.B
                count := 0.U(wide)
            }.otherwise {
                when(offset === 4.U(parameter.addrWidth)) {
                    val interval = addWrap(count, 1.U(wide), wide)
                    running := false.B
                    // The first interval after reset is warmup (cold caches, cold branch history); it is dropped
                    // here so the aggregates are the same distribution a host would keep.
                    when(warm) {
                        warm := false.B
                    }.otherwise {
                        last := interval
                        steps := addWrap(steps, 1.U(wide), wide)
                        sum := addWrap(sum, interval, wide)
                        maxCycles := (interval > maxCycles) ? (interval, maxCycles)
                        minCycles := (interval < minCycles) ? (interval, minCycles)
                    }
                }
            }
        }

        val index = Node(offset.asBits).bits(4, 2).asUInt
        val readFull = muxTree(
            index,
            Seq(steps, last, maxCycles, minCycles, sum, 0.U(wide), 0.U(wide), 0.U(wide))
        )
        val readData = Node(readFull.asBits).bits(width - 1, 0).asUInt

        when(fire) {
            respValid := true.B
            respData := isWrite ? (0.U(width), readData)
            respUser := io.bus.req.bits.user
            respId := io.bus.req.bits.id
        }.otherwise {
            when(respValid & io.bus.resp.ready) {
                respValid := false.B
            }
        }

        io.bus.resp.valid := respValid
        io.bus.resp.bits.data := respData
        io.bus.resp.bits.user := respUser
        io.bus.resp.bits.id := respId

        val stepsStat = parameter.stats.stat("steps", BusRegions.Bus, "control steps the timer recorded")
        stepsStat.set(true.B, steps)
        val lastStat = parameter.stats.stat("last", BusRegions.Bus, "last control step, in cycles")
        lastStat.set(true.B, last)
        val maxStat = parameter.stats.stat("max", BusRegions.Bus, "longest control step, in cycles")
        maxStat.set(true.B, maxCycles)
        val minStat = parameter.stats.stat("min", BusRegions.Bus, "shortest control step, in cycles")
        minStat.set(true.B, minCycles)
        val sumStat = parameter.stats.stat("sum", BusRegions.Bus, "sum of the recorded control steps, in cycles")
        sumStat.set(true.B, sum)
