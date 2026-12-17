package nzea_top

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.back.fp.FpuStyle
import nzea_core.back.int.ExecPolicy
import nzea_core.back.mem.MemPolicy
import nzea_core.config.{BpuConfig, BypassLevel, CoreConfig, CoreProfile, CsrPath, IssuePolicy, PowerPolicy}
import nzea_core.front.FrontPolicy
import nzea_core.isa.Isa
import nzea_rtl.RtlFlow
import nzea_rtl.stat.StatScope

/** The core level top's parameter: the level's configuration tree plus the knobs that shape the dump.
  *
  * The design is the tree ([[TopConfig]], today a single core); `flow`, `bypass`, `bpu`, `lsqDepth`, `stats` and
  * `clockHz` are the dump's own knobs — a knob the core's modules do not consume does not belong here either. `stats`
  * is the scope the level's statistics are attributed to: the generator's entry point hands the design's root down;
  * `clockHz` feeds the platform time base. The top's bus stand-in answers in one cycle: the platform's memory path
  * belongs to the tile, not to this top.
  */
case class NzeaCoreParameter(
    config: TopConfig,
    flow: RtlFlow,
    bypass: BypassLevel,
    bpu: Option[BpuConfig],
    lsqDepth: Int,
    stats: StatScope,
    clockHz: Int,
    exec: ExecPolicy,
    power: PowerPolicy,
    csrPath: CsrPath,
    mem: MemPolicy,
    fpu: FpuStyle,
    front: FrontPolicy,
    issue: IssuePolicy
) extends Parameter

object NzeaCoreParameter:

    def forProfile(profile: CoreProfile): NzeaCoreParameter =
        val knobs = profile.resolve
        NzeaCoreParameter(
            config = TopConfig(core = CoreConfig(isa = Isa("riscv32i"), defaultPc = 0x80000000L)),
            flow = RtlFlow.Verilator,
            bypass = knobs.bypass,
            bpu = knobs.bpu,
            lsqDepth = knobs.lsqDepth,
            stats = StatScope.root,
            clockHz = 50_000_000,
            exec = knobs.exec,
            power = knobs.power,
            csrPath = knobs.csrPath,
            mem = knobs.mem,
            fpu = knobs.fpu,
            front = knobs.front,
            issue = knobs.issue
        )

    def default: NzeaCoreParameter = forProfile(CoreProfile.Baseline)

    given upickle.default.ReadWriter[NzeaCoreParameter] = upickle.default.macroRW
