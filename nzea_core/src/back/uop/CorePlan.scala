package nzea_core.back

import nzea_core.back.int.{IntOp, SysuOp}
import nzea_core.back.mem.MemOp
import nzea_core.config.{CoreConfig, CoreParams, OpProducer}
import nzea_core.isa.Backend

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

case class CompletionPlan(depth: Int):
    require(depth == 0 || (depth >= 2 && Integer.bitCount(depth) == 1), s"invalid completion depth $depth")
    val entryCount = math.max(1, depth)
    val tagWidth = Integer.numberOfTrailingZeros(entryCount)
    val offerCount = entryCount + 1

final class CorePlan(config: CoreConfig):
    require(!config.isa.hasF || config.isa.name == "riscv32imf", "FP32 requires RV32IMF")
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
