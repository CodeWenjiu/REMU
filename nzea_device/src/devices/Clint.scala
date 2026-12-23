package nzea_device.devices

import java.lang.foreign.Arena

import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_rtl.RtlFlow
import nzea_rtl.bus.LiteBusRW
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

/** The RISC-V CLINT: an `mtime` counter and `mtimecmp`, with the timer interrupt.
  *
  * The memory map, relative to `base`: `0x0000` msip, `0x4000`/`0x4004` `mtimecmp` low/high, `0xBFF8`/`0xBFFC` `mtime`
  * low/high. `mtime` free-runs; a write sets `mtimecmp`, a read selects a register. The request's `user`/`id` are
  * captured at acceptance because the master has moved on when the answer is due. The timer line leaves through the
  * boundary pin; the counter's reset and the bus side are separate resets because a load holds the core and must not
  * clear the platform's clock.
  *
  * Two facts the counter does not share with the device's clock:
  *
  *   - its rate is the platform's, not the clock's: after `n` cycles `mtime` has advanced by `floor(n * timeHz /
  *     clockHz)` ticks, even when the two rates do not divide evenly;
  *   - it is the one state a core's reset must not clear. A load holds the core — that hold *is* the tile's reset — and
  *     the platform's time is not the core's, so the counter hangs off `timeResetN` while the bus side hangs off
  *     `resetN`. Both resets are on this one clock, and the time reset's reasons are a subset of the core's, so a write
  *     can never be racing the counter's own reset.
  */
case class ClintParameter(
    addrWidth: Int,
    dataWidth: Int,
    userWidth: Int,
    idWidth: Int,
    base: Long,
    clockHz: Int,
    flow: RtlFlow,
    timeHz: Int
) extends Parameter:
    require(addrWidth >= 1, s"addrWidth must be >= 1, got $addrWidth")
    require(dataWidth >= 32, s"dataWidth must be at least 32, got $dataWidth")
    require(userWidth >= 1, s"userWidth must be >= 1, got $userWidth")
    require(idWidth >= 1, s"idWidth must be >= 1, got $idWidth")
    require(base >= 0, s"base must be >= 0, got $base")
    require(clockHz > 0, s"clockHz must be positive, got $clockHz")
    require(timeHz > 0, s"timeHz must be positive, got $timeHz")
    require(timeHz <= clockHz, s"the time base cannot exceed the clock: $timeHz Hz against $clockHz Hz")

given upickle.default.ReadWriter[ClintParameter] = upickle.default.macroRW

class ClintLayers(parameter: ClintParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class ClintPins(using TypeImpl, ConstructorApi) extends Bundle:
    val timer_interrupt = Aligned(Bool())

class ClintIO(parameter: ClintParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())

    /** The counter's own reset: the bus side is the device's, this one is the platform's. */
    val timeResetN = Flipped(Reset())

    val bus = Flipped(new LiteBusRW(parameter.addrWidth, parameter.dataWidth, parameter.userWidth, parameter.idWidth))
    val boundary = Aligned(new ClintPins)

class ClintProbe(parameter: ClintParameter) extends DVBundle[ClintParameter, ClintLayers](parameter)

@generator
object Clint extends Generator[ClintParameter, ClintLayers, ClintIO, ClintProbe]:
    override def moduleName(parameter: ClintParameter): String = "Clint"

    def architecture(parameter: ClintParameter) =
        val io = summon[Interface[ClintIO]]
        given ClockScope = ClockScope.posedge(io.clock)

        // The counter, off the platform's reset ([[ClintParameter]]): it outlives a load, and it counts at `timeHz`
        // whatever this device's clock is.
        val (mtime, mtimecmp, nextTime) = ResetScope.syncActiveLow(io.timeResetN):
            val mtime = RegInit(0.U(64))
            // All ones, matching remu's CLINT: nothing is due until software programs a deadline.
            val mtimecmp = RegInit(BigInt("ffffffffffffffff", 16).U(64))
            val unitHz = BigInt(parameter.clockHz).gcd(BigInt(parameter.timeHz)).toInt
            val divisor = parameter.clockHz / unitHz
            val step = parameter.timeHz / unitHz
            // Keep the divider and its counter one edge ahead: the IRQ compares the time about to be
            // sampled by mtime, without putting the incrementer in front of the deadline comparison.
            val nextTime = RegInit((if divisor == 1 then 1 else 0).U(64))
            val tick: Referable[Bool] =
                if divisor == 1 then true.B
                else
                    val phaseWidth = log2Ceil(divisor)
                    val phase = RegInit(step.U(phaseWidth))
                    val threshold = (divisor - step).U(phaseWidth)
                    val advance = if step == 1 then phase === threshold else phase >= threshold
                    when(advance) {
                        phase := (if step == 1 then 0.U(phaseWidth) else subWrap(phase, threshold, phaseWidth))
                    }.otherwise {
                        phase := addWrap(phase, step.U(phaseWidth), phaseWidth)
                    }
                    advance
            val bits = Node(nextTime.asBits)
            val words = (0 until 64 by 16).map { low =>
                val word = bits.bits(low + 15, low).asUInt
                val advance =
                    if low == 0 then tick
                    else tick & (bits.bits(low - 1, 0).asUInt === ((BigInt(1) << low) - 1).U(low))
                (advance ? (addWrap(word, 1.U(16), 16), word)).asBits
            }
            nextTime := words.reverse.reduce(_ ## _).asUInt
            mtime := nextTime
            (mtime, mtimecmp, nextTime)

        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val dw = parameter.dataWidth
        val busy = RegInit(false.B)
        val respUser = RegInit(0.U(parameter.userWidth))
        val respId = RegInit(0.U(parameter.idWidth))
        val respData = RegInit(0.U(dw))

        io.bus.req.ready := !busy
        io.bus.resp.valid := busy
        io.bus.resp.bits.data := respData
        io.bus.resp.bits.user := respUser
        io.bus.resp.bits.id := respId

        val addr = io.bus.req.bits.addr
        val addrMask = (BigInt(1) << parameter.addrWidth) - 1
        def regAddr(offset: Int) = ((BigInt(parameter.base) + offset) & addrMask).U(parameter.addrWidth)
        val cmpLoAddr = regAddr(0x4000)
        val cmpHiAddr = regAddr(0x4004)
        val reqFire = io.bus.req.valid & io.bus.req.ready

        // The values a guard writes are named outside it, so every operand lives in the module body and no node is
        // created inside a region that a sibling region would have to reference. The registers are 32-bit; a wider
        // bus access touches their low word, and a read zero-extends them to the bus width.
        val cmpHi = Node(mtimecmp.asBits).bits(63, 32)
        val cmpLo = Node(mtimecmp.asBits).bits(31, 0)
        val mtimeHi = Node(mtime.asBits).bits(63, 32)
        val mtimeLo = Node(mtime.asBits).bits(31, 0)
        val wdataLo = Node(io.bus.req.bits.wdata.asBits).bits(31, 0)
        val write = reqFire & io.bus.req.bits.wen
        val writeLo = write & (addr === cmpLoAddr)
        val writeHi = write & (addr === cmpHiAddr)
        mtimecmp := ((writeHi ? (wdataLo, cmpHi)) ## (writeLo ? (wdataLo, cmpLo))).asUInt
        val timerInterrupt = ResetScope.syncActiveLow(io.timeResetN):
            val timerInterrupt = RegInit(false.B)
            // Select comparison results, not operands: a write can coincide with a tick and arrives late from the fabric.
            val hi = Node(nextTime.asBits).bits(63, 32).asUInt
            val lo = Node(nextTime.asBits).bits(31, 0).asUInt
            val hiPast = writeHi ? (hi > wdataLo.asUInt, hi > cmpHi.asUInt)
            val hiEqual = writeHi ? (hi === wdataLo.asUInt, hi === cmpHi.asUInt)
            val loDue = writeLo ? (lo >= wdataLo.asUInt, lo >= cmpLo.asUInt)
            timerInterrupt := hiPast | (hiEqual & loDue)
            timerInterrupt
        val readData = muxLookup(addr, 0.U(dw))(
            Seq(
                cmpLoAddr -> cmpLo.asBits.pad(dw).asUInt,
                cmpHiAddr -> cmpHi.asBits.pad(dw).asUInt,
                regAddr(0xbff8) -> mtimeLo.asBits.pad(dw).asUInt,
                regAddr(0xbffc) -> mtimeHi.asBits.pad(dw).asUInt
            )
        )

        when(reqFire) {
            respUser := io.bus.req.bits.user
            respId := io.bus.req.bits.id
            busy := true.B
            when(!io.bus.req.bits.wen) { respData := readData }
        }

        when(io.bus.resp.valid & io.bus.resp.ready) { busy := false.B }

        io.boundary.timer_interrupt := timerInterrupt
