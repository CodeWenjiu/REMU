package nzea_top

import java.lang.foreign.Arena

import me.jiuyang.stdlib.ValidIO
import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.{Core, CoreParameter}
import nzea_core.back.mem.{DbusUser, MemPath}
import nzea_core.front.ifu.{IbusUser, Ifu}
import nzea_core.isa.{CsrType, Gpr, Irq}
import nzea_device.PlatformDevices
import nzea_device.PlatformDevices
import nzea_device.devices.{
    BenchTimer,
    BenchTimerParameter,
    BusDpiDevice,
    BusDpiDeviceParameter,
    Clint,
    ClintParameter,
    Debugger,
    DebuggerParameter,
    IbusDpiDevice,
    IbusDpiDeviceParameter
}
import nzea_rtl.bus.{LiteBusRO, LiteBusRW}
import nzea_rtl.stdlib.*
import nzea_sideband.CommitTrace
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

class NzeaCoreLayers(parameter: NzeaCoreParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class NzeaCoreIO(parameter: NzeaCoreParameter) extends HWBundle(parameter):
    private val width = parameter.config.core.width
    val clock = Flipped(Clock())
    val reset = Flipped(Reset())

    val ibus: Option[BundleField[LiteBusRO]] =
        Option.when(!parameter.flow.bridges)(Aligned(Ifu.busType(parameter.config.core)))

    val dbus: Option[BundleField[LiteBusRW]] =
        Option.when(!parameter.flow.bridges)(Aligned(MemPath.dbusType(parameter.config.core)))

    val fp_trace = Option.when(parameter.config.core.isa.hasF)(Aligned(ValidIO(new nzea_sideband.FpTrace)))

    val commit_msg: Option[BundleField[ValidIO[CommitTrace]]] =
        Option.when(!parameter.flow.bridges)(
            Aligned(ValidIO(new CommitTrace(width, Gpr.indexWidth, CsrType.addrWidth)))
        )

    val irq: Option[BundleField[UInt]] = Option.when(!parameter.flow.bridges)(Flipped(UInt(32)))

class NzeaCoreProbe(parameter: NzeaCoreParameter) extends DVBundle[NzeaCoreParameter, NzeaCoreLayers](parameter)

/** The core level's top: the core, plus the shape the flow asked for.
  *
  * A flow that reads the design through DPI gets the core's interfaces wired straight into the bridges that call
  * `bus_read` / `bus_write` / `commit_trace` — the module remu loads, with `clock` and `reset` named and polarised
  * exactly as its Verilator wrapper drives them (`reset` high for the first hundred cycles, then low). Every other flow
  * reads the design as hardware, so the interfaces are the top's own ports. The one conversion at this boundary is the
  * reset: the tree takes active-low `resetN`, so the active-high boundary signal is inverted here and nowhere else.
  */
@generator
object NzeaCore extends Generator[NzeaCoreParameter, NzeaCoreLayers, NzeaCoreIO, NzeaCoreProbe]:
    override def moduleName(parameter: NzeaCoreParameter): String = "NzeaCore"

    def architecture(parameter: NzeaCoreParameter) =
        val io = summon[Interface[NzeaCoreIO]]
        given ClockScope = ClockScope.posedge(io.clock)

        val c = parameter.config.core
        val resetN: Node[Reset] = (!io.reset.asBool).asReset

        val core =
            Core.instantiate(
                CoreParameter(
                    c.isa,
                    c.defaultPc,
                    parameter.flow,
                    PlatformDevices.mmioWindows(parameter.flow),
                    parameter.bypass,
                    parameter.bpu,
                    parameter.lsqDepth,
                    parameter.stats.child(Core.Source),
                    parameter.exec,
                    parameter.power,
                    parameter.csrPath,
                    parameter.mem,
                    parameter.fpu,
                    parameter.front,
                    parameter.issue
                )
            )
        io.fp_trace.zip(core.io.fp_trace).foreach((out, trace) => out :<= trace)
        core.io.clock := io.clock
        core.io.resetN := resetN

        if parameter.flow.bridges then
            // The core top's bus stand-in answers in one cycle: the platform's memory path belongs to the tile.
            val ibus = IbusDpiDevice.instantiate(
                IbusDpiDeviceParameter(
                    c.width,
                    c.width,
                    IbusUser.userWidth(c.width),
                    Ifu.busIdWidth,
                    1
                )
            )
            val dbus = BusDpiDevice.instantiate(
                BusDpiDeviceParameter(c.width, c.width, DbusUser.userWidth, MemPath.busIdWidth, 1)
            )
            val debugger =
                Debugger.instantiate(DebuggerParameter(c.width, Gpr.indexWidth, CsrType.addrWidth, parameter.flow))

            ibus.io.clock := io.clock
            ibus.io.resetN := resetN
            dbus.io.clock := io.clock
            dbus.io.resetN := resetN
            debugger.io.clock := io.clock
            debugger.io.resetN := resetN

            // The step timer is the one device this top carries itself: everything else is the simulator's, but the
            // harness's aggregates have to be real counters in both flows.
            val timer = BenchTimer.instantiate(
                BenchTimerParameter(
                    c.width,
                    c.width,
                    DbusUser.userWidth,
                    MemPath.busIdWidth,
                    PlatformDevices.BenchTimerBase.toLong,
                    PlatformDevices.BenchTimerSize.toLong,
                    parameter.stats.child("bench_timer"),
                    parameter.flow
                )
            )
            timer.io.clock := io.clock
            timer.io.resetN := resetN

            val clint = Clint.instantiate(
                ClintParameter(
                    c.width,
                    c.width,
                    DbusUser.userWidth,
                    MemPath.busIdWidth,
                    PlatformDevices.ClintBase.toLong,
                    parameter.clockHz,
                    parameter.flow,
                    PlatformDevices.TimeHz
                )
            )
            clint.io.clock := io.clock
            clint.io.resetN := resetN
            // The platform's time is not the core's: a load must not set it back. The bridge flow has no separate time
            // reset, so the counter's epoch is simulation time zero.
            clint.io.timeResetN := true.B.asReset
            core.io.irq := clint.io.boundary.timer_interrupt ? (Irq.MtipBit.U(32), 0.U(32))

            val timerLocal = subWrap(core.io.dbus.req.bits.addr, PlatformDevices.BenchTimerBase.U(c.width), c.width)
            val timerSelect = timerLocal < PlatformDevices.BenchTimerSize.U(c.width)
            val clintLocal = subWrap(core.io.dbus.req.bits.addr, PlatformDevices.ClintBase.U(c.width), c.width)
            val clintSelect = clintLocal < PlatformDevices.ClintSize.U(c.width)
            val pending = Reg(UInt(2))
            when(!resetN.asBool) { pending := 0.U(2) }
            val reqFire = core.io.dbus.req.valid & core.io.dbus.req.ready

            core.io.dbus.req.ready := muxCase(
                dbus.io.bus.req.ready,
                Seq((timerSelect, timer.io.bus.req.ready), (clintSelect, clint.io.bus.req.ready))
            )
            timer.io.bus.req.valid := core.io.dbus.req.valid & timerSelect
            clint.io.bus.req.valid := core.io.dbus.req.valid & clintSelect
            timer.io.bus.req.bits :<= core.io.dbus.req.bits
            clint.io.bus.req.bits :<= core.io.dbus.req.bits
            dbus.io.bus.req.valid := core.io.dbus.req.valid & !timerSelect & !clintSelect
            dbus.io.bus.req.bits :<= core.io.dbus.req.bits
            timer.io.bus.resp.ready := core.io.dbus.resp.ready
            clint.io.bus.resp.ready := core.io.dbus.resp.ready
            dbus.io.bus.resp.ready := core.io.dbus.resp.ready
            core.io.dbus.resp.valid := muxCase(
                dbus.io.bus.resp.valid,
                Seq((pending === 1.U(2), timer.io.bus.resp.valid), (pending === 2.U(2), clint.io.bus.resp.valid))
            )
            core.io.dbus.resp.bits.data := muxCase(
                dbus.io.bus.resp.bits.data,
                Seq(
                    (pending === 1.U(2), timer.io.bus.resp.bits.data),
                    (pending === 2.U(2), clint.io.bus.resp.bits.data)
                )
            )
            core.io.dbus.resp.bits.user := muxCase(
                dbus.io.bus.resp.bits.user,
                Seq(
                    (pending === 1.U(2), timer.io.bus.resp.bits.user),
                    (pending === 2.U(2), clint.io.bus.resp.bits.user)
                )
            )
            core.io.dbus.resp.bits.id := muxCase(
                dbus.io.bus.resp.bits.id,
                Seq((pending === 1.U(2), timer.io.bus.resp.bits.id), (pending === 2.U(2), clint.io.bus.resp.bits.id))
            )

            when(core.io.dbus.resp.valid & core.io.dbus.resp.ready) { pending := 0.U(2) }
            when(reqFire) {
                pending := muxCase(0.U(2), Seq((timerSelect, 1.U(2)), (clintSelect, 2.U(2))))
            }

            ibus.io.bus :<>= core.io.ibus
            debugger.io.trace :<>= core.io.commit_msg
            debugger.io.irq := core.io.irq
            debugger.io.trap :<= core.io.trap_report
        else
            io.ibus.get :<>= core.io.ibus
            io.dbus.get :<>= core.io.dbus
            io.commit_msg.get :<= core.io.commit_msg
            core.io.irq := io.irq.get
