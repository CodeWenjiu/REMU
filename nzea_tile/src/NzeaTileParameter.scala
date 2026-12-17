package nzea_tile

import mainargs.TokensReader
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_cache.config.{CacheConfig, CacheStorageKind}
import nzea_core.back.fp.FpuStyle
import nzea_core.back.int.ExecPolicy
import nzea_core.back.mem.MemPolicy
import nzea_core.config.{BpuConfig, BypassLevel, CoreConfig, CoreProfile, CsrPath, IssuePolicy, PowerPolicy}
import nzea_core.front.FrontPolicy
import nzea_core.isa.Isa
import nzea_rtl.RtlFlow
import nzea_rtl.stat.StatScope
import nzea_device.{DeviceSpec, PlatformDevices}

/** The tile level's parameter: the core knobs it passes down, the flow whose hardware it builds, and the windows the
  * level above answers. The device inventory is not a parameter — the platform states what hardware a build has
  * (`nzea_device.PlatformDevices`) — and answering a window is an *increment* on it: an external entry shadows the the
  * same-named device, so a caller adds to [[externals]] and never prunes the flow's list. The tile derives the core's
  * MMIO windows from these two lists, so the map is stated once and never accepted from a caller. The clock rate is the
  * level's own fact (the tile is handed a clock, not a frequency): the devices whose timing is a rate — the UART's bit
  * period — derive it from [[clockHz]].
  */
case class NzeaTileParameter(
    config: CoreConfig,
    flow: RtlFlow,
    clockHz: Int,
    bypass: BypassLevel,
    bpu: Option[BpuConfig],
    lsqDepth: Int,
    icache: Option[CacheConfig],
    dcache: Option[CacheConfig],
    tcm: Boolean,
    stats: StatScope,
    externals: Seq[ExternalSpec],
    exec: ExecPolicy,
    power: PowerPolicy,
    csrPath: CsrPath,
    mem: MemPolicy,
    fpu: FpuStyle,
    front: FrontPolicy,
    issue: IssuePolicy
) extends Parameter:

    /** What this tile builds: the flow's hardware minus the windows the level above answers. A name is a window's
      * identity, so an external entry shadows the flow's device of that name — the map keeps exactly one entry per
      * window, and forgetting to prune cannot produce two.
      */
    def built: Seq[DeviceSpec] = PlatformDevices.devices(flow).filterNot(d => externals.exists(_.name == d.name))

/** The tile's cache flags (`--icache` / `--dcache`): which cache to build, or none. A flag cannot be absent and
  * explicit at the same time, so this type says both in one token — `none` is a value like any other.
  */
enum CacheChoice:
    case Off
    case Geometry(config: CacheConfig)

object CacheChoice:

    given TokensReader.Simple[CacheChoice] with
        def shortName = "none|setsxwaysxlineBytes:replacement:storage"

        def read(strs: Seq[String]): Either[String, CacheChoice] =
            strs.lastOption match
                case None                                            => Left("cache requires a value")
                case Some(token) if token.trim.toLowerCase == "none" => Right(Off)
                case Some(token)                                     => CacheConfig.parse(token).map(Geometry.apply)

    def of(cache: Option[CacheConfig]): CacheChoice = cache.fold(Off)(Geometry.apply)

    def toOption(choice: CacheChoice): Option[CacheConfig] = choice match
        case Off         => None
        case Geometry(c) => Some(c)

object NzeaTileParameter:

    /** The baseline: the tile's own values, the bridge platform's hardware (`nzea_device` states the inventory), the
      * rate a bridge-flow build ignores (no device hardware is built there), and no external windows — a level that
      * answers none is a level with nothing above it yet.
      */
    def forProfile(profile: CoreProfile): NzeaTileParameter =
        val knobs = profile.resolve
        val dcacheConfig = profile match
            case CoreProfile.Baseline | CoreProfile.Area => CacheConfig.baseline(CacheStorageKind.Registers)
            case _                                       => CacheConfig.writeBack(CacheStorageKind.Registers)
        NzeaTileParameter(
            config = CoreConfig(Isa("riscv32i"), 0x80000000L),
            flow = RtlFlow.Verilator,
            clockHz = 50000000,
            bypass = knobs.bypass,
            bpu = knobs.bpu,
            lsqDepth = knobs.lsqDepth,
            icache = Some(CacheConfig.baseline(CacheStorageKind.Registers)),
            dcache = Some(dcacheConfig),
            tcm = false,
            stats = StatScope.root,
            externals = Seq.empty,
            exec = knobs.exec,
            power = knobs.power,
            csrPath = knobs.csrPath,
            mem = knobs.mem,
            fpu = knobs.fpu,
            front = knobs.front,
            issue = knobs.issue
        )

    def default: NzeaTileParameter = forProfile(CoreProfile.Baseline)

    given upickle.default.ReadWriter[NzeaTileParameter] = upickle.default.macroRW
