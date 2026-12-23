package nzea_core.back.int

import nzea_core.isa.Isa
import nzea_rtl.TestFlow
import utest.*

object IntArithmeticSimTest extends TestSuite:
    private val tb = os.Path(sys.env("MILL_WORKSPACE_ROOT")) / "nzea_core" / "test" / "int_arith.sv"

    private def lowerAlu(isa: Isa, style: AluStyle): String =
        val p = AluParameter(isa, 0L, style)
        TestFlow.lower(
            Alu.moduleName(p),
            cfg => os.write(cfg, upickle.default.write(p)),
            cfg => Alu.main(Array("design", cfg.toString))
        )

    private def lowerBru(width: Int, style: AluStyle): String =
        val p = BruParameter(width, style)
        TestFlow.lower(
            Bru.moduleName(p),
            cfg => os.write(cfg, upickle.default.write(p)),
            cfg => Bru.main(Array("design", cfg.toString))
        )

    private def simulate(width: Int, isa: Isa, style: AluStyle): Unit =
        val dir = os.temp.dir(prefix = "nzea-int-arith")
        try
            os.write(dir / "Alu.sv", lowerAlu(isa, style))
            os.write(dir / "Bru.sv", lowerBru(width, style))
            os.proc(
                "iverilog",
                "-g2012",
                "-s",
                "int_arith",
                "-o",
                "int_arith.vvp",
                s"-Pint_arith.W=$width",
                dir / "Alu.sv",
                dir / "Bru.sv",
                tb
            ).call(cwd = dir)
            val run = os.proc("vvp", "int_arith.vvp").call(cwd = dir, timeout = 10000)
            assert(run.out.text().contains("INT_ARITH PASS"))
        finally os.remove.all(dir)

    val tests = Tests:
        test("RV32 carry ALU and branch unit")(simulate(32, Isa("riscv32i"), AluStyle.Carry))
        test("RV64 carry ALU and branch unit")(simulate(64, Isa("riscv64i"), AluStyle.Carry))
        test("RV32 compact ALU and branch unit")(simulate(32, Isa("riscv32i"), AluStyle.Compact))
        test("RV64 compact ALU and branch unit")(simulate(64, Isa("riscv64i"), AluStyle.Compact))
