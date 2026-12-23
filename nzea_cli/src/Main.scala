package nzea_cli

import mainargs.{arg, main, ParserForClass, TokensReader}
import nzea_core.back.fp.FpuStyle
import nzea_core.back.int.{AluStyle, DivStyle, ExecPolicy, MulStyle}
import nzea_core.back.mem.MemPolicy
import nzea_core.config.{BpuConfig, BypassLevel, CoreConfig, CoreProfile, CsrPath, IssuePolicy, PowerPolicy}
import nzea_core.front.FrontPolicy
import nzea_device.PlatformDevices
import nzea_fpga.{FpgaElaborate, TopParameter}
import nzea_rtl.{DumpRegistry, Elaborate, Lowering, RtlFlow}
import nzea_rtl.stat.{StatRegistry, StatSchema}
import nzea_tile.*
import nzea_top.{NzeaCore, NzeaCoreElaborate, NzeaCoreParameter, TopConfig, TopConfigArgs}

case class PredictorChoice(config: Option[BpuConfig])

object PredictorChoice:

    given TokensReader.Simple[PredictorChoice] with
        def shortName = "off|" + BpuConfig.syntax

        def read(strs: Seq[String]): Either[String, PredictorChoice] =
            strs.lastOption match
                case None                                            => Left("bpu requires a value")
                case Some(text) if text.trim.equalsIgnoreCase("off") => Right(PredictorChoice(None))
                case Some(text) => BpuConfig.parse(text).map(config => PredictorChoice(Some(config)))

/** The flag surface of a dump: one field per flag, the doc string its help text.
  *
  * A default that describes the command (which level, where the RTL goes) lives here; one that picks out the design
  * derives from the level's `default` parameter, so the baseline is stated once. The tree's flags are mirrors
  * (`TopConfigArgs` → `CoreConfigArgs`, beside the baseline in `nzea_top`), and mainargs flattens the groups — the
  * flags stay `--isa` / `--defaultPc` — and accepts both spellings of a field name (`--defaultPc` and `--default-pc`).
  */
@main(name = "nzea dump", doc = "Elaborate one design to Verilog. The core, tile, subject and fpga targets are ported.")
case class CliArgs(
    @arg(doc = "which level to elaborate: core, tile, subject or fpga") target: String = "core",
    @arg(doc = "the platform the RTL is shaped for; an fpga build's platform is its --board") platform: String =
        "yosys",
    config: TopConfigArgs,
    @arg(doc = "verilator-shaped RTL or synthesis-shaped RTL; a board is always synthesis-shaped")
    flow: RtlFlow = CliArgs.coreBaseline.flow,
    @arg(doc = "the design's clock, in Hz; the UART and CLINT derive their timing from it")
    clockHz: Int = CliArgs.tileBaseline.clockHz,
    @arg(doc = "core, tile or fpga optimization profile: baseline, area, ppa, freq or ipc")
    profile: CoreProfile = CoreProfile.Baseline,
    @arg(doc = "forwarding depth: none, commit or execute (overrides --profile)")
    bypass: Option[BypassLevel] = None,
    @arg(doc = "load/store queue depth (a power of two), 0 builds none (overrides --profile)")
    lsqDepth: Option[Int] = None,
    @arg(doc = "ALU implementation: fast or compact (overrides --profile)")
    alu: Option[AluStyle] = None,
    @arg(doc = "MUL implementation: deep-pipe, balanced or iterative (overrides --profile)")
    mul: Option[MulStyle] = None,
    @arg(doc = "DIV implementation: restoring1b, early-out or radix4 (overrides --profile)")
    div: Option[DivStyle] = None,
    @arg(doc = "power optimization: none or isolate (overrides --profile)")
    power: Option[PowerPolicy] = None,
    @arg(doc = "CSR queue storage: per-entry or sideband (overrides --profile)")
    csrPath: Option[CsrPath] = None,
    @arg(doc = "memory policy: sb<0|2|4>:<lsu|cq> (overrides --profile)")
    mem: Option[MemPolicy] = None,
    @arg(doc = "FPU implementation: serial or pipelined (overrides --profile)")
    fpu: Option[FpuStyle] = None,
    @arg(doc = "frontend buffer policy: ibuf<0|2|4|8> (overrides --profile)")
    front: Option[FrontPolicy] = None,
    @arg(doc = "issue policy: single (overrides --profile)")
    issue: Option[IssuePolicy] = None,
    @arg(doc =
        "core or tile predictor: off, bimodal:P:B, gshare:P:B:H or tage:P:B:C:U:N/H/T[,N/H/T...][+targets:shared|split|conditional][+index:low|xor][+snapshots:N][+ways:N][+fill:direct|pipe][+restart:registered|early][+read:next|ahead][+target:full|page][+lookup:inline|staged][+train:direct|pipe][+history:resolved|spec][+ras:N][+pht:regs|ram][+btb:regs|ram][+protect:N][+returns:btb|N][+predecode:off|jal|pair|both]"
    )
    bpu: Option[PredictorChoice] = None,
    @arg(doc = "instruction cache: a geometry, or 'none' (only --target tile)") icache: CacheChoice =
        CacheChoice.of(CliArgs.tileBaseline.icache),
    @arg(doc = "data cache: a geometry, or 'none' (only --target tile)") dcache: CacheChoice =
        CacheChoice.of(CliArgs.tileBaseline.dcache),
    @arg(doc = "enable 32 KiB ITCM and 16 KiB DTCM on tile") tcm: Boolean = CliArgs.tileBaseline.tcm,
    @arg(doc = "the FPGA board (--target fpga)") board: String = "lxb_artix7",
    @arg(doc = "core clock frequency in MHz (--target fpga)") clockMHz: Double = 100.0,
    @arg(doc = "probe names or globs to keep in an fpga dump; empty keeps none (--target fpga)") probes: String = "",
    @arg(doc = "output dir; defaults to build/<target>/<platform>/<isa>") outDir: String = ""
):

    /** The ISA both levels are built for: what the out dir and the message name. */
    def isaName: String = config.core.isa.name

    /** The core level's design: the baseline, with what a flag named overridden. The queue depth is the parameter's own
      * spelling: a power of two, or zero for no queue.
      */
    private def resolveExec(base: ExecPolicy): ExecPolicy =
        ExecPolicy(
            alu = alu.getOrElse(base.alu),
            mul = mul.getOrElse(base.mul),
            div = div.getOrElse(base.div)
        )

    def coreParameter: NzeaCoreParameter =
        val base = NzeaCoreParameter.forProfile(profile)
        base.copy(
            config = TopConfig(core = CoreConfig(isa = config.core.isa, defaultPc = config.core.defaultPc)),
            flow = flow,
            bypass = bypass.getOrElse(base.bypass),
            lsqDepth = lsqDepth.getOrElse(base.lsqDepth),
            bpu = bpu.fold(base.bpu)(_.config),
            clockHz = clockHz,
            exec = resolveExec(base.exec),
            power = power.getOrElse(base.power),
            csrPath = csrPath.getOrElse(base.csrPath),
            mem = mem.getOrElse(base.mem),
            fpu = fpu.getOrElse(base.fpu),
            front = front.getOrElse(base.front),
            issue = issue.getOrElse(base.issue)
        )

    /** The tile level's design: the tile's own baseline, with the ISA, flow and cache choices a flag named overridden.
      *
      * The tile's hardware is the flow's — its device inventory is no flag — and its external windows are no dump flag
      * either: a window the level above answers exists only where there is a level above (its parameter carries them —
      * [[NzeaTileParameter.externals]]), so a CLI dump is the baseline platform, with none.
      */
    def tileParameter: NzeaTileParameter =
        val base = NzeaTileParameter.forProfile(profile)
        base.copy(
            config = CoreConfig(isa = config.core.isa, defaultPc = config.core.defaultPc),
            flow = flow,
            clockHz = clockHz,
            bypass = bypass.getOrElse(base.bypass),
            lsqDepth = lsqDepth.getOrElse(base.lsqDepth),
            bpu = bpu.fold(base.bpu)(_.config),
            icache = CacheChoice.toOption(icache),
            tcm = tcm,
            dcache = CacheChoice.toOption(dcache),
            exec = resolveExec(base.exec),
            power = power.getOrElse(base.power),
            csrPath = csrPath.getOrElse(base.csrPath),
            mem = mem.getOrElse(base.mem),
            fpu = fpu.getOrElse(base.fpu),
            front = front.getOrElse(base.front),
            issue = issue.getOrElse(base.issue)
        )

object CliArgs:

    /** What a dump with no flags builds: each level's parameter owns its baseline, and the flag defaults that pick it
      * out derive from the same values, so the two cannot drift apart.
      */
    private val coreBaseline = NzeaCoreParameter.default
    private val tileBaseline = NzeaTileParameter.default

/** Elaborate one design to Verilog.
  *
  * The flags the simulators pass — `just dump --target <level> --isa <isa> --outDir <dir>` — are the contract; the
  * others have defaults for local runs.
  */
object Main:

    private def lowering(flow: RtlFlow): Seq[String] = Lowering.of(flow)

    def main(args: Array[String]): Unit =
        val cli = ParserForClass[CliArgs].constructOrExit(args.toSeq)
        require(
            cli.profile == CoreProfile.Baseline || cli.target == "core" || cli.target == "tile" || cli.target == "fpga",
            "--profile requires --target core, tile or fpga"
        )
        require(
            cli.bypass.isEmpty || cli.target == "core" || cli.target == "tile",
            "--bypass requires --target core or tile"
        )
        require(cli.bpu.isEmpty || cli.target == "core" || cli.target == "tile", "--bpu requires --target core or tile")
        require(
            cli.platform == "yosys" || cli.platform == "fpga",
            s"unknown platform '${cli.platform}'"
        )
        // The build tree is `<target>/<platform>/<isa>` under `build/`: which level, what it is built for, and the ISA.
        // The flow is what a dump *is*, not where it goes — a path names one directory per design, so a level's
        // directory holds the dump its last command made (the simulators name their own with `--outDir`). An fpga
        // build's platform is its board: it is what the RTL is shaped for, and it is how boards stay apart.
        val platform = cli.target match
            case "fpga" => cli.board
            case _      => cli.platform
        val outDir =
            if cli.outDir.nonEmpty then os.Path(cli.outDir, os.pwd)
            else os.pwd / "build" / cli.target / platform / cli.isaName

        // Generating a level is that level's top's concern (`NzeaCoreElaborate` / `NzeaTileElaborate` / `FpgaElaborate`);
        // what stays here is the CLI's: lowering the linked circuit and writing the bodies that travel with the RTL.
        cli.target match
            case "core"    => dumpCore(cli.coreParameter, outDir)
            case "tile"    => dumpTile(cli.tileParameter, outDir)
            case "subject" => dumpSubject(cli.clockHz, outDir)
            case "fpga"    => dumpFpga(cli, outDir)
            case other     => require(false, s"unknown --target '$other' (ported: core, tile, subject, fpga)")

    private def dumpCore(parameter: NzeaCoreParameter, outDir: os.Path): Unit =
        NzeaCoreElaborate.withLinked(parameter): circuit =>
            Elaborate.verilogInto(circuit, outDir, lowering(parameter.flow))
            emitCounters(outDir, parameter.flow, NzeaCore.moduleName(parameter))
            DumpRegistry.emitAll(outDir)
        os.write.over(outDir / "resolved-config.json", upickle.default.write(parameter, indent = 2) + "\n")
        println(s"elaborated core:${parameter.config.core.isa.name} into $outDir")

    private def dumpTile(parameter: NzeaTileParameter, outDir: os.Path): Unit =
        NzeaTileElaborate.withLinked(parameter): circuit =>
            Elaborate.verilogInto(circuit, outDir, lowering(parameter.flow))
            emitCounters(outDir, parameter.flow, NzeaTile.moduleName(parameter))
            DumpRegistry.emitAll(outDir)
        os.write.over(outDir / "resolved-config.json", upickle.default.write(parameter, indent = 2) + "\n")
        println(s"elaborated tile:${parameter.config.isa.name} into $outDir")

    /** The subject level: not a design of this repository's, but the RTL every external design is measured behind
      * ([[SubjectRtl]]). What a subject adds is its own design and the adapter to that boundary.
      */
    private def dumpSubject(clockHz: Int, outDir: os.Path): Unit =
        SubjectRtl.emit(outDir, clockHz)
        println(s"elaborated subject RTL into $outDir (clock $clockHz Hz)")

    /** The FPGA level: a board top, always shaped for synthesis — a board build is not a flow's choice, so `--flow`
      * does not reach it. Every part that is used registers its own artifacts as it is instantiated ([[DumpRegistry]]),
      * so the CLI only asks for what was registered.
      */
    private def dumpFpga(cli: CliArgs, outDir: os.Path): Unit =
        require(cli.board == "lxb_artix7", s"unknown --board '${cli.board}' (ported: lxb_artix7)")
        val probes = cli.probes.split(",").iterator.map(_.trim).filter(_.nonEmpty).toSeq
        val parameter = TopParameter(cli.config.core.isa, cli.profile, cli.clockMHz, probes)
        FpgaElaborate.withLinked(parameter): circuit =>
            Elaborate.verilogInto(circuit, outDir, Lowering.of(RtlFlow.Yosys))
            DumpRegistry.emitAll(outDir)
        println(s"elaborated fpga:${cli.board}:${cli.isaName} (profile=${cli.profile.name}, clock=${cli.clockMHz} MHz) into $outDir")

    /** The counter schema, written beside the RTL it belongs to: a simulator reads the counters through VPI and
      * interprets them through the schema. It is the one artifact that stays in the CLI's hands, because it is the one
      * that depends on *how* the dump is taken (a flow that carries no counters has no schema) rather than on what the
      * design used — everything else registers itself with [[DumpRegistry]].
      */
    private def emitCounters(outDir: os.Path, flow: RtlFlow, design: String): Unit =
        if flow.counters then
            StatRegistry.emitBoxes(outDir)
            StatSchema.emit(outDir.toString, design, StatRegistry.schema)
