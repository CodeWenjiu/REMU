package nzea_cli

import nzea_device.PlatformDevices
import nzea_device.devices.*
import nzea_rtl.{Elaborate, Lowering, RtlFlow}
import nzea_rtl.stat.{StatRegistry, StatScope}

/** The RTL a subject carries besides its own design: the two bus stand-ins the simulator answers, and the step timer.
  *
  * They are emitted at the subject boundary's own widths ([[userWidth]] / [[idWidth]]) so an external design only has
  * to adapt its native ports to the module names and port lists here, and the same `BenchTimer` the core and tile dumps
  * use with a different width. The timer's counters are the `stat_bench_timer_*` boxes, emitted beside the modules.
  */
object SubjectRtl:

    val addrWidth: Int = 32
    val dataWidth: Int = 32
    val userWidth: Int = 4
    val idWidth: Int = 1
    val ibusLatency: Int = 1
    val dbusLatency: Int = 1

    private val ibus = IbusDpiDeviceParameter(addrWidth, dataWidth, userWidth, idWidth, ibusLatency)
    private val dbus = BusDpiDeviceParameter(addrWidth, dataWidth, userWidth, idWidth, dbusLatency)

    private val timer = BenchTimerParameter(
        addrWidth,
        dataWidth,
        userWidth,
        idWidth,
        PlatformDevices.BenchTimerBase.toLong,
        PlatformDevices.BenchTimerSize.toLong,
        StatScope(Seq("bench_timer")),
        RtlFlow.Verilator
    )

    def emit(outDir: os.Path, clockHz: Int): Unit =
        val clint = ClintParameter(
            addrWidth,
            dataWidth,
            userWidth,
            idWidth,
            PlatformDevices.ClintBase.toLong,
            clockHz,
            RtlFlow.Verilator,
            PlatformDevices.TimeHz
        )
        val scratch = os.temp.dir(prefix = "nzea-subject-rtl")
        try
            Elaborate.withLinked(
                BenchTimer.moduleName(timer),
                scratch,
                configFile =>
                    val dir = configFile / os.up
                    IbusDpiDevice.main(
                        Array("config", (dir / "ibus.json").toString) ++
                            Seq(
                                "--addrWidth",
                                addrWidth.toString,
                                "--dataWidth",
                                dataWidth.toString,
                                "--userWidth",
                                userWidth.toString,
                                "--idWidth",
                                idWidth.toString,
                                "--latency",
                                ibusLatency.toString
                            )
                    )
                    BusDpiDevice.main(
                        Array("config", (dir / "dbus.json").toString) ++
                            Seq(
                                "--addrWidth",
                                addrWidth.toString,
                                "--dataWidth",
                                dataWidth.toString,
                                "--userWidth",
                                userWidth.toString,
                                "--idWidth",
                                idWidth.toString,
                                "--latency",
                                dbusLatency.toString
                            )
                    )
                    BenchTimer.main(
                        Array("config", configFile.toString) ++
                            Seq(
                                "--addrWidth",
                                addrWidth.toString,
                                "--dataWidth",
                                dataWidth.toString,
                                "--userWidth",
                                userWidth.toString,
                                "--idWidth",
                                idWidth.toString,
                                "--base",
                                PlatformDevices.BenchTimerBase.toString,
                                "--size",
                                PlatformDevices.BenchTimerSize.toString,
                                "--stats",
                                "bench_timer",
                                "--flow",
                                timer.flow.segment
                            )
                    )
                    Clint.main(
                        Array("config", (dir / "clint.json").toString) ++
                            Seq(
                                "--addrWidth",
                                addrWidth.toString,
                                "--dataWidth",
                                dataWidth.toString,
                                "--userWidth",
                                userWidth.toString,
                                "--idWidth",
                                idWidth.toString,
                                "--base",
                                PlatformDevices.ClintBase.toString,
                                "--clockHz",
                                clockHz.toString,
                                "--timeHz",
                                PlatformDevices.TimeHz.toString,
                                "--flow",
                                RtlFlow.Verilator.segment
                            )
                    )
                ,
                configFile =>
                    val dir = configFile / os.up
                    IbusDpiDevice.main(Array("design", (dir / "ibus.json").toString))
                    BusDpiDevice.main(Array("design", (dir / "dbus.json").toString))
                    BenchTimer.main(Array("design", configFile.toString))
                    Clint.main(Array("design", (dir / "clint.json").toString))
            ): circuit =>
                Elaborate.verilogInto(circuit, outDir, Lowering.of(RtlFlow.Verilator))
                StatRegistry.emitBoxes(outDir)
        finally os.remove.all(scratch)
