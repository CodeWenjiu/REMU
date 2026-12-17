package nzea_core.back

import nzea_core.back.fp.FpuStyle
import nzea_core.back.int.{ExecPolicy, IntOp, SysuOp}
import nzea_core.back.mem.{MemOp, MemPolicy}
import nzea_core.config.{CoreConfig, CoreParams, IssuePolicy, OpProducer}
import nzea_core.isa.{Backend, Ext, Xlen}

enum RegClass:
    case Gpr, Fpr, Csr

enum FuTiming:
    case Fixed(latency: Int, initiationInterval: Int)
    case Variable

object FuTiming:
    val mulStages = 3

    def integer(op: IntOp): FuTiming = op match
        case IntOp.Sysu(SysuOp.FENCE)                    => Variable
        case IntOp.Alu(_) | IntOp.Bru(_) | IntOp.Sysu(_) => Fixed(1, 1)
        case IntOp.Mul(_)                                => Fixed(mulStages + 1, 1)
        case IntOp.Div(_)                                => Variable

case class ExeUnitSpec(
    name: String,
    backend: Backend,
    reads: Map[RegClass, Int],
    writes: Map[RegClass, Int],
    timing: FuTiming,
    bypassable: Boolean
):
    require(name.nonEmpty, "execution unit name must be non-empty")
    require(reads.values.forall(_ >= 0) && writes.values.forall(_ >= 0), s"negative port count in $name")

case class CompletionPlan(depth: Int):
    require(depth == 0 || (depth >= 2 && Integer.bitCount(depth) == 1), s"invalid completion depth $depth")
    val entryCount = math.max(1, depth)
    val tagWidth = Integer.numberOfTrailingZeros(entryCount)
    val offerCount = entryCount + 1

final class CorePlan(
    config: CoreConfig,
    exec: ExecPolicy,
    mem: MemPolicy,
    fpu: FpuStyle,
    issue: IssuePolicy
):

    require(
        !config.isa.hasF || (config.isa.xlen == Xlen.Rv32 && config.isa.hasM &&
            (config.isa.extensions -- Set(Ext.I, Ext.M, Ext.F, Ext.C)).isEmpty),
        "FP32 requires RV32IMF(C)"
    )

    val intOps = IntOp.set(config.isa)
    val memOps = MemOp.set(config.isa)

    val params = CoreParams(
        config,
        Backend.width,
        Backend.values.toSeq.map {
            case Backend.INT => OpProducer("int", Backend.INT.lit, intOps.width)
            case Backend.MEM => OpProducer("mem", Backend.MEM.lit, memOps.width)
        }
    )

    val singleCycle = intOps.cases.filter(op => FuTiming.integer(op) == FuTiming.Fixed(1, 1))

    val exeUnits: Seq[ExeUnitSpec] =
        val base = Seq(
            ExeUnitSpec(
                "alu",
                Backend.INT,
                Map(RegClass.Gpr -> 2),
                Map(RegClass.Gpr -> 1),
                FuTiming.Fixed(1, 1),
                bypassable = true
            ),
            ExeUnitSpec(
                "bru",
                Backend.INT,
                Map(RegClass.Gpr -> 2),
                Map(RegClass.Gpr -> 1),
                FuTiming.Fixed(1, 1),
                bypassable = true
            ),
            ExeUnitSpec(
                "sysu",
                Backend.INT,
                Map(RegClass.Gpr -> 1, RegClass.Csr -> 1),
                Map(RegClass.Gpr -> 1, RegClass.Csr -> 1),
                FuTiming.Variable,
                bypassable = true
            ),
            ExeUnitSpec(
                "lsu",
                Backend.MEM,
                Map(RegClass.Gpr -> 2),
                Map(RegClass.Gpr -> 1),
                FuTiming.Variable,
                bypassable = mem.storeBufferDepth > 0
            )
        )
        val mulDiv =
            if config.isa.hasM then
                val mulTiming =
                    if exec.mul.pipelined then FuTiming.Fixed(exec.mul.stages + 1, 1) else FuTiming.Variable
                Seq(
                    ExeUnitSpec(
                        s"mul:${exec.mul.name}",
                        Backend.INT,
                        Map(RegClass.Gpr -> 2),
                        Map(RegClass.Gpr -> 1),
                        mulTiming,
                        bypassable = false
                    ),
                    ExeUnitSpec(
                        s"div:${exec.div.name}",
                        Backend.INT,
                        Map(RegClass.Gpr -> 2),
                        Map(RegClass.Gpr -> 1),
                        FuTiming.Variable,
                        bypassable = false
                    )
                )
            else Seq.empty
        val fp =
            if config.isa.hasF then
                Seq(
                    ExeUnitSpec(
                        s"fpu:${fpu.name}",
                        Backend.INT,
                        Map(RegClass.Fpr -> 3, RegClass.Gpr -> 1),
                        Map(RegClass.Fpr -> 1, RegClass.Gpr -> 1),
                        FuTiming.Variable,
                        bypassable = false
                    )
                )
            else Seq.empty
        base ++ mulDiv ++ fp

    val gprReadPorts: Int = exeUnits.map(_.reads.getOrElse(RegClass.Gpr, 0)).max * issue.width
    val gprWritePorts: Int = issue.width
    val fprReadPorts: Int = exeUnits.map(_.reads.getOrElse(RegClass.Fpr, 0)).max
    val fprWritePorts: Int = if config.isa.hasF then 1 else 0
    val bypassUnits: Seq[ExeUnitSpec] = exeUnits.filter(_.bypassable)

    def report: String =
        val units = exeUnits.map(_.name).mkString(",")
        s"${params.report} | issue=${issue.name} gpr=${gprReadPorts}R${gprWritePorts}W fpr=${fprReadPorts}R${fprWritePorts}W units=[$units]"

object CorePlan:

    def apply(config: CoreConfig): CorePlan =
        new CorePlan(config, ExecPolicy.baseline, MemPolicy.baseline, FpuStyle.Serial, IssuePolicy.baseline)

    def apply(
        config: CoreConfig,
        exec: ExecPolicy,
        mem: MemPolicy,
        fpu: FpuStyle,
        issue: IssuePolicy
    ): CorePlan =
        new CorePlan(config, exec, mem, fpu, issue)
