package nzea_bench

import nzea_rtl.TestFlow
import nzea_tile.NzeaTileParameter
import nzea_top.NzeaCoreParameter
import utest.*

object NzeaBenchElaborateTest extends TestSuite:

    private def tile(): String =
        val parameter = NzeaTileParameter.default
        TestFlow.lower(
            NzeaBenchTile.moduleName(parameter),
            configFile => os.write.over(configFile, upickle.default.write(parameter)),
            configFile => NzeaBenchTile.main(Array("design", configFile.toString))
        )

    private def core(): String =
        val parameter = NzeaCoreParameter.default
        TestFlow.lower(
            NzeaBenchCore.moduleName(parameter),
            configFile => os.write.over(configFile, upickle.default.write(parameter)),
            configFile => NzeaBenchCore.main(Array("design", configFile.toString))
        )

    val tests = Tests:

        test("the tile is one benchmark object behind the harness"):
            val sv = tile()
            assert(sv.contains("module NzeaBenchTile("))
            assert(sv.contains("stat_bench_cycle"))

        test("the core is another benchmark object behind the harness"):
            val sv = core()
            assert(sv.contains("module NzeaBenchCore("))
            assert(sv.contains("stat_bench_cycle"))
