package nzea_device

import nzea_device.devices.{Clint, ClintParameter, given}
import nzea_rtl.{Elaborate, Lowering, RtlFlow}
import utest.*

object ClintSimTest extends TestSuite:
    private val tb = os.Path(sys.env("MILL_WORKSPACE_ROOT")) / "nzea_device" / "test" / "clint_irq.sv"

    private def simulate(clockMHz: Int): Unit =
        val p = ClintParameter(
            32,
            32,
            4,
            1,
            PlatformDevices.ClintBase.toLong,
            clockMHz * 1_000_000,
            RtlFlow.Yosys,
            PlatformDevices.TimeHz
        )
        val dir = os.temp.dir(prefix = "nzea-clint")
        try
            Elaborate.withLinked(
                Clint.moduleName(p),
                dir,
                cfg => os.write(cfg, upickle.default.write(p)),
                cfg => Clint.main(Array("design", cfg.toString))
            )(Elaborate.verilogInto(_, dir, Lowering.of(p.flow)))
            os.proc(
                "iverilog",
                "-g2012",
                "-s",
                "clint_irq",
                "-o",
                "clint.vvp",
                "-f",
                "filelist.f",
                s"-Pclint_irq.CLOCK_MHZ=$clockMHz",
                s"-Pclint_irq.TIME_MHZ=${p.timeHz / 1_000_000}",
                tb
            ).call(cwd = dir)
            val run = os.proc("vvp", "clint.vvp").call(cwd = dir, timeout = 10000)
            assert(run.out.text().contains("CLINT_IRQ PASS"))
        finally os.remove.all(dir)

    val tests = Tests:
        test("integer divider")(simulate(140))
        test("power-of-two divider")(simulate(160))
        test("fractional divider")(simulate(133))
        test("192 MHz divider")(simulate(192))
        test("tick every cycle")(simulate(10))
