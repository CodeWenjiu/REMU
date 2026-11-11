package nzea_top

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.{BpuConfig, BpuStrategy, BypassLevel, CoreConfig}
import nzea_core.isa.Isa
import nzea_rtl.RtlFlow
import nzea_rtl.stat.StatScope

/** The core level top's parameter: the level's configuration tree plus the knobs that shape the dump.
  *
  * The design is the tree ([[TopConfig]], today a single core); `flow`, `bypass`, `bpu`, `lsqDepth`, `stats` and
  * `memoryLatency` are the dump's own knobs — a knob the core's modules do not consume does not belong here either.
  * `stats` is the scope the level's statistics are attributed to: the generator's entry point hands the design's root
  * down; `memoryLatency` is the platform's, stated by the top that answers the bridges.
  */
case class NzeaCoreParameter(
    config: TopConfig,
    flow: RtlFlow,
    bypass: BypassLevel,
    bpu: Option[BpuConfig],
    lsqDepth: Int,
    stats: StatScope,
    /** Cycles the platform's memory takes to answer this top's bridges. One is the answer register alone — an ideal
      * memory, which is what a difftest run wants; a benchmark object states the platform's measured path instead.
      */
    memoryLatency: Int
) extends Parameter

object NzeaCoreParameter:

    /** The baseline: what a caller starts from before it overrides anything. A caller changes what it means to change
      * (`copy(config = …)`) and leaves the rest alone, so the knobs it has no opinion on — the forwarding level, the
      * predictor, the queue, the counter scope — are written down once, here, instead of at every construction site.
      * The memory is the answer register alone: a difftest run's core talks to an ideal memory, and a benchmark object
      * states the measured path itself.
      */
    def default: NzeaCoreParameter = NzeaCoreParameter(
        config = TopConfig(core = CoreConfig(isa = Isa("riscv32i"), defaultPc = 0x80000000L)),
        flow = RtlFlow.Verilator,
        bypass = BypassLevel.Execute,
        bpu = Some(BpuConfig(BpuStrategy.Bimodal(64, 4), None)),
        lsqDepth = 4,
        stats = StatScope.root,
        memoryLatency = 1
    )

    given upickle.default.ReadWriter[NzeaCoreParameter] = upickle.default.macroRW
