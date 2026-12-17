package nzea_top

import nzea_core.back.fp.FpuStyle
import nzea_core.back.int.{AluStyle, DivStyle, ExecPolicy, MulStyle}
import nzea_core.back.mem.MemPolicy
import nzea_core.config.{
    BpuConfig,
    BpuStrategy,
    BypassLevel,
    CoreConfig,
    CoreProfile,
    CsrPath,
    IssuePolicy,
    PowerPolicy
}
import nzea_core.front.FrontPolicy
import nzea_core.isa.Isa
import nzea_rtl.RtlFlow
import nzea_rtl.stat.StatScope
import utest.*

/** The top's parameter: it carries the design tree and each module's own config unchanged, and round-trips through the
  * config file the generator reads.
  */
object NzeaCoreParameterTest extends TestSuite:

    private val parameter =
        NzeaCoreParameter(
            TopConfig(CoreConfig(Isa("riscv32im"), 0x80000000L)),
            RtlFlow.Yosys,
            BypassLevel.Commit,
            Some(BpuConfig(BpuStrategy.Bimodal(128, 8), None)),
            4,
            StatScope.root,
            50_000_000,
            ExecPolicy.baseline,
            PowerPolicy.baseline,
            CsrPath.PerEntry,
            MemPolicy.baseline,
            FpuStyle.Serial,
            FrontPolicy.baseline,
            IssuePolicy.Single
        )

    val tests = Tests:
        test("the parameter carries the tree and keeps the modules' own"):
            assert(parameter.config.core.width == 32)
            assert(parameter.config.core.defaultPc == 0x80000000L)
            assert(parameter.bypass.commit)
            assert(parameter.bpu.map(_.name) == Some("bimodal:128:8"))
            assert(parameter.lsqDepth == 4)
            assert(parameter.clockHz == 50_000_000)
            assert(!parameter.flow.bridges)

        test("it round-trips through the config file"):
            val text = upickle.default.write(parameter)
            assert(upickle.default.read[NzeaCoreParameter](text) == parameter)
            // No predictor is the field's absence: it round-trips as one too.
            val none = parameter.copy(bpu = None)
            assert(upickle.default.read[NzeaCoreParameter](upickle.default.write(none)) == none)

        test("profiles expand consistently and round-trip"):
            assert(NzeaCoreParameter.forProfile(CoreProfile.Baseline) == NzeaCoreParameter.default)
            for profile <- CoreProfile.values do
                val expanded = NzeaCoreParameter.forProfile(profile)
                assert(upickle.default.read[NzeaCoreParameter](upickle.default.write(expanded)) == expanded)
            val area = NzeaCoreParameter.forProfile(CoreProfile.Area)
            assert(area.bpu.isEmpty && area.lsqDepth == 0 && area.bypass == BypassLevel.Commit)
            val ipc = NzeaCoreParameter.forProfile(CoreProfile.Ipc)
            assert(ipc.lsqDepth == 8 && ipc.bpu.nonEmpty)
