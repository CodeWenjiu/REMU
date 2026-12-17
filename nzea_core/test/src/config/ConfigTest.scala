package nzea_core.config

import mainargs.TokensReader
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.back.{CompletionPlan, CorePlan, FuTiming}
import nzea_core.back.fp.FpuStyle
import nzea_core.back.int.{AluStyle, DivStyle, ExecPolicy, IntOp, MulStyle, SysuOp}
import nzea_core.back.mem.{MemOp, MemPolicy}
import nzea_core.front.FrontPolicy
import nzea_core.isa.{Backend, ExceptionCode, Isa}
import nzea_rtl.TestFlow
import nzea_rtl.stdlib.*
import utest.*

case class CoreParamsUsageTestParameter(isa: Isa, defaultPc: Long) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)

given upickle.default.ReadWriter[CoreParamsUsageTestParameter] = upickle.default.macroRW

private def testParams(parameter: CoreParamsUsageTestParameter): CoreParams = CorePlan(parameter.config).params

class CoreParamsUsageTestLayers(parameter: CoreParamsUsageTestParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

/** The ports are as wide as the contract says, and nothing in this class picks a width by hand. */
class CoreParamsUsageTestIO(parameter: CoreParamsUsageTestParameter) extends HWBundle(parameter):
    private val params = testParams(parameter)
    private val intOps = IntOp.set(parameter.config.isa)

    val dispatch = Flipped(UInt(params.dispatchWidth))
    val op = Flipped(UInt(params.opWidth))
    val is_mem = Aligned(Bool())
    val alu_op = Aligned(UInt(intOps.payloadWidth))
    val mem_op = Aligned(UInt(MemOp.set(parameter.config.isa).payloadWidth))

class CoreParamsUsageTestProbe(parameter: CoreParamsUsageTestParameter)
    extends DVBundle[CoreParamsUsageTestParameter, CoreParamsUsageTestLayers](parameter)

/** Resolving is pure and cheap, so every class that needs the contract resolves it from the parameter itself; the
  * numbers come from one function and nobody re-derives them.
  */
@generator
object CoreParamsUsageTestModule
    extends Generator[
        CoreParamsUsageTestParameter,
        CoreParamsUsageTestLayers,
        CoreParamsUsageTestIO,
        CoreParamsUsageTestProbe
    ]:
    override def moduleName(p: CoreParamsUsageTestParameter): String = "CoreParamsUsageTest"

    def architecture(parameter: CoreParamsUsageTestParameter) =
        val io = summon[Interface[CoreParamsUsageTestIO]]
        val params = testParams(parameter)
        val intOps = IntOp.set(parameter.config.isa)
        println(s"elaborating: ${params.report}")

        io.is_mem := io.dispatch === Backend.MEM.lit.U(params.dispatchWidth)
        io.alu_op := intOps.payload(io.op)
        io.mem_op := MemOp.set(parameter.config.isa).payload(io.op)

object ConfigTest extends TestSuite:

    /** riscv32i: no M units, so the int window is a payload column plus a two-bit tag for the three units that exist.
      */
    private val intOps = IntOp.set(CoreConfig(Isa("riscv32i"), 0x80000000L).isa)
    private val config = CoreConfig(Isa("riscv32i"), 0x80000000L)
    private val declared = Seq(OpProducer("int", 0, 17), OpProducer("mem", 1, 9))

    private val module = CoreParamsUsageTestModule.moduleName(
        CoreParamsUsageTestParameter(Isa("riscv32i"), 0x80000000L)
    )

    private lazy val sv = TestFlow.lower(
        module,
        cfg =>
            CoreParamsUsageTestModule.main(
                Array("config", cfg.toString, "--isa", "riscv32i", "--defaultPc", "2147483648")
            ),
        cfg => CoreParamsUsageTestModule.main(Array("design", cfg.toString))
    )

    private lazy val ports = TestFlow.ports(sv, module)

    val tests = Tests:
        test("every level round-trips through the file and the token"):
            for level <- BypassLevel.values do
                assert(BypassLevel.parseOrThrow(level.name) == level)
                assert(upickle.default.read[BypassLevel](upickle.default.write(level)) == level)

        test("the flag reader takes the same token"):
            val reader = summon[TokensReader[BypassLevel]]
            for level <- BypassLevel.values do assert(reader.read(Seq("--bypass", level.name)) == Right(level))

        test("a deeper level implies the shallower link"):
            assert(!BypassLevel.None.commit)
            assert(!BypassLevel.Commit.execute)
            assert(BypassLevel.Commit.commit)
            assert(BypassLevel.Execute.commit && BypassLevel.Execute.execute)

        test("unknown levels are rejected, and the old spellings with them"):
            assert(BypassLevel.parse("wb").isLeft)
            assert(BypassLevel.parse("writeback").isLeft)
            assert(BypassLevel.parse("none") == Right(BypassLevel.None))
            assert(BypassLevel.parse("COMMIT") == Right(BypassLevel.Commit))
            assert(BypassLevel.parse("execute") == Right(BypassLevel.Execute))

        test("the report names the links that reach the read"):
            assert(BypassLevel.None.report == "none")
            assert(BypassLevel.Commit.report == "commit -> register read")
            assert(BypassLevel.Execute.report == "execute -> register read")

        test("the core plan resolves only implemented units and keeps their tag order"):
            for name <- Seq("riscv32i", "riscv32im", "riscv64i", "riscv64im") do
                val c = CoreConfig(Isa(name), 0x80000000L)
                val plan = CorePlan(c)
                assert(plan.params == CorePlan(c).params)
                assert(plan.params.declared.map(_.dispatch) == Backend.values.toSeq.map(_.lit))
                assert(plan.singleCycle == Seq(IntOp.alu, IntOp.bru, IntOp.sysu))
                assert(plan.intOps.contains(IntOp.mul) == c.isa.hasM)
                assert(plan.intOps.contains(IntOp.div) == c.isa.hasM)
                assert(plan.params.opWidth == math.max(plan.intOps.width, plan.memOps.width))
            assert(FuTiming.integer(IntOp.mul) == FuTiming.Fixed(4, 1))
            assert(FuTiming.integer(IntOp.div) == FuTiming.Variable)
            assert(FuTiming.integer(IntOp.Sysu(SysuOp.FENCE)) == FuTiming.Variable)

        test("completion tags cover exactly the allocated entries"):
            for depth <- Seq(0, 2, 4, 8, 16, 32, 64) do
                val plan = CompletionPlan(depth)
                assert(plan.entryCount == math.max(1, depth))
                assert((1 << plan.tagWidth) == plan.entryCount)
                assert(plan.offerCount == plan.entryCount + 1)
            for depth <- Seq(-2, 1, 3, 5, 12) do intercept[IllegalArgumentException](CompletionPlan(depth))

        test("the longest window sizes the shared field"):
            val params = CoreParams(config, dispatchWidth = 1, declared)
            println(params.report)
            assert(params.opWidth == 17)
            assert(params.widestOp == "int")
            assert(params.dispatchWidth == 1)
            assert(params.dataWidth == 32)
            assert(params.pcWidth == 32)

        test("adding a wider producer moves the field for everyone"):
            val params = CoreParams(config, dispatchWidth = 2, declared :+ OpProducer("fp", 2, 25))
            println(params.report)
            assert(params.opWidth == 25)
            assert(params.widestOp == "fp")

        test("a declaration that breaks the contract fails before any hardware exists"):
            val outOfField =
                intercept[IllegalArgumentException](
                    CoreParams(config, dispatchWidth = 1, declared :+ OpProducer("fp", 2, 8))
                )
            println(outOfField.getMessage)
            assert(outOfField.getMessage.contains("dispatch id does not fit the 1-bit field: fp=2"))

            val duplicate =
                intercept[IllegalArgumentException](
                    CoreParams(config, dispatchWidth = 2, declared :+ OpProducer("int", 2, 8))
                )
            assert(duplicate.getMessage.contains("duplicate producer names: int, mem, int"))

            val empty = intercept[IllegalArgumentException](CoreParams(config, dispatchWidth = 1, Seq.empty))
            assert(empty.getMessage.contains("no op producer declared"))

        test("the resolved contract is what reaches the hardware"):
            assert(sv.contains(s"module $module("))
            assert(
                ports == Map(
                    "dispatch" -> 1,
                    "op" -> intOps.width,
                    "is_mem" -> 1,
                    "alu_op" -> intOps.payloadWidth,
                    "mem_op" -> MemOp.set(CoreConfig(Isa("riscv32i"), 0x80000000L).isa).payloadWidth
                )
            )

        test("every profile parses, round-trips and expands to valid knobs"):
            val reader = summon[TokensReader[CoreProfile]]
            for profile <- CoreProfile.values do
                assert(CoreProfile.parseOrThrow(profile.name) == profile)
                assert(upickle.default.read[CoreProfile](upickle.default.write(profile)) == profile)
                assert(reader.read(Seq("--profile", profile.name)) == Right(profile))
                val knobs = profile.resolve
                assert(CompletionPlan(knobs.lsqDepth).entryCount >= 1)
            assert(CoreProfile.parse("turbo").isLeft)
            assert(
                CoreProfile.Baseline.resolve == CoreKnobs(
                    BypassLevel.Execute,
                    Some(BpuConfig.baseline),
                    4,
                    ExecPolicy(AluStyle.Compact, MulStyle.Balanced, DivStyle.Restoring1b),
                    PowerPolicy(true),
                    CsrPath.Sideband,
                    MemPolicy(0, true),
                    FpuStyle.Serial,
                    FrontPolicy.baseline,
                    IssuePolicy.Single
                )
            )
            assert(
                CoreProfile.Area.resolve == CoreKnobs(
                    BypassLevel.Commit,
                    None,
                    0,
                    ExecPolicy(AluStyle.Compact, MulStyle.Iterative, DivStyle.Restoring1b),
                    PowerPolicy(true),
                    CsrPath.Sideband,
                    MemPolicy(0, true),
                    FpuStyle.Serial,
                    FrontPolicy.baseline,
                    IssuePolicy.Single
                )
            )
            assert(
                CoreProfile.Ppa.resolve.mem == MemPolicy(2, true) &&
                    CoreProfile.Ppa.resolve.fpu == FpuStyle.Pipelined &&
                    CoreProfile.Ppa.resolve.front == FrontPolicy.baseline
            )
            assert(CoreProfile.Freq.resolve.exec == ExecPolicy(AluStyle.Fast, MulStyle.DeepPipe, DivStyle.EarlyOut))
            assert(
                CoreProfile.Ipc.resolve.mem == MemPolicy(4, true) &&
                    CoreProfile.Ipc.resolve.exec.div == DivStyle.Radix4 &&
                    CoreProfile.Ipc.resolve.front == FrontPolicy(8)
            )

        test("declarative CorePlan derives execution units, ports and supports RVC/RV32IMFC"):
            for isaName <- Seq("riscv32i", "riscv32im", "riscv32imc", "riscv32imf", "riscv32imfc", "riscv64imc") do
                val c = CoreConfig(Isa(isaName), 0x80000000L)
                val knobs = CoreProfile.Ppa.resolve
                val plan = CorePlan(c, knobs.exec, knobs.mem, knobs.fpu, knobs.issue)
                assert(plan.gprReadPorts == 2 && plan.gprWritePorts == 1)
                assert(plan.fprReadPorts == (if c.isa.hasF then 3 else 0))
                assert(plan.fprWritePorts == (if c.isa.hasF then 1 else 0))
                assert(plan.exeUnits.exists(_.name == "alu"))
                assert(plan.exeUnits.exists(_.name.startsWith("mul:")) == c.isa.hasM)
                assert(plan.exeUnits.exists(_.name.startsWith("fpu:")) == c.isa.hasF)
                assert(plan.bypassUnits.exists(_.name == "lsu") == (knobs.mem.storeBufferDepth > 0))
                assert(plan.report.contains("issue=single"))
            assert(FrontPolicy.parse("ibuf4") == Right(FrontPolicy(4)))
            assert(FrontPolicy.parse("ibuf3").isLeft)
            assert(IssuePolicy.parse("single") == Right(IssuePolicy.Single))
            assert(IssuePolicy.parse("dual").isLeft)
            assert(ExceptionCode.IllegalInstruction.code == 2 && ExceptionCode.EcallM.code == 11)
