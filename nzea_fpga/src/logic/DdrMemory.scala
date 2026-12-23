package nzea_fpga.logic

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_fpga.device.ddr3.{Ddr3BusAdapter, Ddr3BusAdapterParameter, Ddr3PadNames, Ddr3Side, Ddr3SideParameter}
import nzea_fpga.{BoardLogic, Clocks, LogicNeeds, Logics}
import nzea_rtl.bus.{LiteBusCdc, LiteBusCdcParameter, LiteBusRW}
import nzea_rtl.probe.Probes
import nzea_rtl.stdlib.*

case class DdrMemoryParameter(
    addrWidth: Int,
    dataWidth: Int,
    userWidth: Int,
    idWidth: Int,
    base: Long,
    syncStages: Int
) extends Parameter:
    require(addrWidth >= 1, s"addrWidth must be >= 1, got $addrWidth")
    require(dataWidth >= 1, s"dataWidth must be >= 1, got $dataWidth")
    require(userWidth >= 1, s"userWidth must be >= 1, got $userWidth")
    require(idWidth >= 1, s"idWidth must be >= 1, got $idWidth")
    require(base >= 0, s"base must be >= 0, got $base")

given upickle.default.ReadWriter[DdrMemoryParameter] = upickle.default.macroRW

class DdrMemoryLayers(parameter: DdrMemoryParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class DdrMemoryIO(parameter: DdrMemoryParameter) extends HWRecord(parameter):
    Logics.declare(this, DdrMemory.needs)

    Flipped("nearClock", Clock())
    Flipped("nearResetN", Reset())

    Flipped("core", new LiteBusRW(parameter.addrWidth, parameter.dataWidth, parameter.userWidth, parameter.idWidth))
    Flipped("load", new LiteBusRW(parameter.addrWidth, parameter.dataWidth, parameter.userWidth, parameter.idWidth))

    Flipped("coreHeld", Bool())

class DdrMemoryProbe(parameter: DdrMemoryParameter) extends DVRecord[DdrMemoryParameter, DdrMemoryLayers](parameter)

@generator
object DdrMemory extends Generator[DdrMemoryParameter, DdrMemoryLayers, DdrMemoryIO, DdrMemoryProbe], BoardLogic:
    override def moduleName(parameter: DdrMemoryParameter): String = "DdrMemory"

    override def needs: LogicNeeds = Ddr3Side.needs

    def architecture(parameter: DdrMemoryParameter) =
        val io = summon[Interface[DdrMemoryIO]]

        val ddr3 = Ddr3Side.instantiate(
            Ddr3SideParameter(
                dq = io.field[Analog](Ddr3PadNames.dq),
                dqsP = io.field[Analog](Ddr3PadNames.dqsP),
                dqsN = io.field[Analog](Ddr3PadNames.dqsN),
                ckP = io.field[Bool](Ddr3PadNames.ckP),
                ckN = io.field[Bool](Ddr3PadNames.ckN),
                addr = io.field[UInt](Ddr3PadNames.addr),
                ba = io.field[UInt](Ddr3PadNames.ba),
                dm = io.field[UInt](Ddr3PadNames.dm),
                rasN = io.field[UInt](Ddr3PadNames.rasN),
                casN = io.field[UInt](Ddr3PadNames.casN),
                weN = io.field[UInt](Ddr3PadNames.weN),
                cke = io.field[Bool](Ddr3PadNames.cke),
                odt = io.field[Bool](Ddr3PadNames.odt),
                resetN = io.field[Bool](Ddr3PadNames.resetN),
                rawResetN = io.field[Bool](Ddr3Side.ButtonPin),
                reset = io.field[Reset](Logics.ResetPort),
                tapsReady = io.field[Bool](Ddr3Side.TapsReadyReason),
                clocks = Clocks.ports(io, Ddr3Side.needs.grids)
            )
        )
        val nearClock = io.field[Clock]("nearClock")
        // Cross calibration once, before the boot and core reset trees combine it with their local reasons.
        // nearResetN itself waits for this verdict, so it cannot reset the synchronizer.
        val readySync = ResetSync.instantiate(ResetSyncParameter())
        readySync.io.clock := nearClock
        readySync.io.rawN := ddr3.ready.asReset
        io.field[Bool](Ddr3Side.ReadyReason) := readySync.io.syncN.asBool
        val nearResetN = io.field[Reset]("nearResetN")
        val core = io.field[LiteBusRW]("core")
        val load = io.field[LiteBusRW]("load")
        val coreHeld = io.field[Bool]("coreHeld")

        val cdc = LiteBusCdc.instantiate(
            LiteBusCdcParameter(
                parameter.addrWidth,
                parameter.dataWidth,
                parameter.userWidth,
                parameter.idWidth,
                parameter.syncStages
            )
        )

        BusCdcXdc.register(parameter.syncStages)
        val adapter = Ddr3BusAdapter.instantiate(
            Ddr3BusAdapterParameter(
                parameter.addrWidth,
                parameter.dataWidth,
                parameter.userWidth,
                parameter.idWidth,
                parameter.base
            )
        )

        cdc.io.nearClock := nearClock
        cdc.io.nearResetN := nearResetN
        cdc.io.farClock := ddr3.clock
        cdc.io.farResetN := ddr3.resetN

        adapter.io.clock := ddr3.clock
        adapter.io.resetN := ddr3.resetN
        adapter.io.narrow :<>= cdc.io.far
        ddr3.bus :<>= adapter.io.ddr

        // BootDdr holds the core in reset while loading, but the single outstanding CDC slot survives that reset.
        ClockScope.posedge(nearClock):
            ResetScope.asyncActiveLow(nearResetN):
                val serving = RegInit(false.B)
                val loadWins = load.req.valid

                // The core may restart before its orphaned response arrives. Remember to drain it or the slot wedges.
                val abandoned = RegInit(false.B)

                cdc.io.near.req.valid := (core.req.valid & !coreHeld) | loadWins
                cdc.io.near.req.bits :<= (loadWins ? (load.req.bits, core.req.bits))

                core.req.ready := !loadWins & !coreHeld & cdc.io.near.req.ready
                load.req.ready := loadWins & cdc.io.near.req.ready

                when(cdc.io.near.req.valid & cdc.io.near.req.ready) {
                    serving := loadWins
                }
                when(coreHeld) {
                    abandoned := true.B
                }
                when(cdc.io.near.resp.valid & cdc.io.near.resp.ready) {
                    serving := false.B
                    abandoned := false.B
                }

                val coreTakes: Referable[Bool] = core.resp.ready | coreHeld | abandoned
                cdc.io.near.resp.ready := serving ? (load.resp.ready, coreTakes)
                load.resp.valid := cdc.io.near.resp.valid & serving
                core.resp.valid := cdc.io.near.resp.valid & !serving
                load.resp.bits :<= cdc.io.near.resp.bits
                core.resp.bits :<= cdc.io.near.resp.bits

                // The ILA samples on a different clock. Probe held near-clock counts, not the live age.
                val age = RegInit(0.U(16))
                age := addWrap(age, 1.U(16), 16)
                val latency = RegInit(0.U(16))
                val latencyMax = RegInit(0.U(16))
                val gap = RegInit(0.U(16))
                val gapMax = RegInit(0.U(16))
                val coreFire = core.req.valid & core.req.ready
                val coreResp = core.resp.valid
                when(coreResp) {
                    latency := age
                    when(age > latencyMax) { latencyMax := age }
                }
                when(coreFire) {
                    gap := age
                    when(age > gapMax) { gapMax := age }
                    age := 1.U(16)
                }
                Probes.mark("ddrLatLast")(latency)
                Probes.mark("ddrLatMax")(latencyMax)
                Probes.mark("ddrGapLast")(gap)
                Probes.mark("ddrGapMax")(gapMax)
