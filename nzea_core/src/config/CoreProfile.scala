package nzea_core.config

import mainargs.TokensReader
import nzea_core.back.fp.FpuStyle
import nzea_core.back.int.{AluStyle, DivStyle, ExecPolicy, MulStyle}
import nzea_core.back.mem.MemPolicy
import nzea_core.front.FrontPolicy
import upickle.default.{readwriter, ReadWriter}

case class CoreKnobs(
    bypass: BypassLevel,
    bpu: Option[BpuConfig],
    lsqDepth: Int,
    exec: ExecPolicy,
    power: PowerPolicy,
    csrPath: CsrPath,
    mem: MemPolicy,
    fpu: FpuStyle,
    front: FrontPolicy,
    issue: IssuePolicy
)

object CoreKnobs:
    given ReadWriter[CoreKnobs] = upickle.default.macroRW

enum CoreProfile:
    case Baseline, Area, Ppa, Freq, Ipc

    def name: String = toString.toLowerCase

    def resolve: CoreKnobs = this match
        case Baseline =>
            CoreKnobs(
                bypass = BypassLevel.Execute,
                bpu = Some(BpuConfig.baseline),
                lsqDepth = 4,
                exec = ExecPolicy(AluStyle.Compact, MulStyle.Balanced, DivStyle.Restoring1b),
                power = PowerPolicy(operandIsolation = true),
                csrPath = CsrPath.Sideband,
                mem = MemPolicy(storeBufferDepth = 0, lsuFormatInLsu = true),
                fpu = FpuStyle.Serial,
                front = FrontPolicy.baseline,
                issue = IssuePolicy.Single
            )
        case Area =>
            CoreKnobs(
                bypass = BypassLevel.Commit,
                bpu = None,
                lsqDepth = 0,
                exec = ExecPolicy(AluStyle.Compact, MulStyle.Iterative, DivStyle.Restoring1b),
                power = PowerPolicy(operandIsolation = true),
                csrPath = CsrPath.Sideband,
                mem = MemPolicy(storeBufferDepth = 0, lsuFormatInLsu = true),
                fpu = FpuStyle.Serial,
                front = FrontPolicy.baseline,
                issue = IssuePolicy.Single
            )
        case Ppa =>
            CoreKnobs(
                bypass = BypassLevel.Execute,
                bpu = Some(
                    BpuConfig.parseOrThrow("bimodal:64:8+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional")
                ),
                lsqDepth = 4,
                exec = ExecPolicy(AluStyle.Compact, MulStyle.Balanced, DivStyle.EarlyOut),
                power = PowerPolicy(operandIsolation = true),
                csrPath = CsrPath.Sideband,
                mem = MemPolicy(storeBufferDepth = 2, lsuFormatInLsu = true),
                fpu = FpuStyle.Pipelined,
                front = FrontPolicy.baseline,
                issue = IssuePolicy.Single
            )
        case Freq =>
            CoreKnobs(
                bypass = BypassLevel.Execute,
                bpu = Some(BpuConfig.baseline),
                lsqDepth = 4,
                exec = ExecPolicy(AluStyle.Fast, MulStyle.DeepPipe, DivStyle.EarlyOut),
                power = PowerPolicy(operandIsolation = false),
                csrPath = CsrPath.Sideband,
                mem = MemPolicy(storeBufferDepth = 2, lsuFormatInLsu = true),
                fpu = FpuStyle.Pipelined,
                front = FrontPolicy.baseline,
                issue = IssuePolicy.Single
            )
        case Ipc =>
            CoreKnobs(
                bypass = BypassLevel.Execute,
                bpu = Some(
                    BpuConfig.parseOrThrow(
                        "tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe+history:spec+ways:4+lookup:staged+fill:pipe+restart:early+read:ahead"
                    )
                ),
                lsqDepth = 8,
                exec = ExecPolicy(AluStyle.Fast, MulStyle.Balanced, DivStyle.Radix4),
                power = PowerPolicy(operandIsolation = true),
                csrPath = CsrPath.Sideband,
                mem = MemPolicy(storeBufferDepth = 4, lsuFormatInLsu = true),
                fpu = FpuStyle.Pipelined,
                front = FrontPolicy(ibufDepth = 8),
                issue = IssuePolicy.Single
            )

object CoreProfile:

    given ReadWriter[CoreProfile] = readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, CoreProfile] =
        values
            .find(_.name.equalsIgnoreCase(token.trim))
            .toRight(s"unknown profile '$token'; known: ${values.map(_.name).mkString(", ")}")

    def parseOrThrow(token: String): CoreProfile =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[CoreProfile] with
        def shortName = values.map(_.name).mkString("|")

        def read(strs: Seq[String]): Either[String, CoreProfile] =
            strs.lastOption.map(parse).getOrElse(Left("profile requires a value"))
