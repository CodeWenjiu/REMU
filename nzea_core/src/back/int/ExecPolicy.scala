package nzea_core.back.int

import mainargs.TokensReader
import upickle.default.{readwriter, ReadWriter}

enum AluStyle:
    case Fast, Compact, Carry

    def name: String = toString.toLowerCase

object AluStyle:
    given ReadWriter[AluStyle] = readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, AluStyle] =
        values
            .find(_.name.equalsIgnoreCase(token.trim))
            .toRight(s"unknown alu style '$token'; known: ${values.map(_.name).mkString(", ")}")

    def parseOrThrow(token: String): AluStyle =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[AluStyle] with
        def shortName = values.map(_.name).mkString("|")

        def read(strs: Seq[String]): Either[String, AluStyle] =
            strs.lastOption.map(parse).getOrElse(Left("alu style requires a value"))

enum MulStyle(val stages: Int, val pipelined: Boolean):
    case DeepPipe extends MulStyle(3, true)
    case Balanced extends MulStyle(3, true)
    case Dsp extends MulStyle(3, true)
    case Iterative extends MulStyle(0, false)

    def name: String = this match
        case DeepPipe  => "deep-pipe"
        case Balanced  => "balanced"
        case Dsp       => "dsp"
        case Iterative => "iterative"

object MulStyle:
    given ReadWriter[MulStyle] = readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, MulStyle] =
        val norm = token.trim.toLowerCase
        values
            .find(v => v.name == norm || v.toString.equalsIgnoreCase(norm))
            .toRight(s"unknown mul style '$token'; known: ${values.map(_.name).mkString(", ")}")

    def parseOrThrow(token: String): MulStyle =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[MulStyle] with
        def shortName = values.map(_.name).mkString("|")

        def read(strs: Seq[String]): Either[String, MulStyle] =
            strs.lastOption.map(parse).getOrElse(Left("mul style requires a value"))

enum DivStyle:
    case Restoring1b, EarlyOut, Radix4

    def name: String = this match
        case Restoring1b => "restoring1b"
        case EarlyOut    => "early-out"
        case Radix4      => "radix4"

object DivStyle:
    given ReadWriter[DivStyle] = readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, DivStyle] =
        val norm = token.trim.toLowerCase
        values
            .find(v => v.name == norm || v.toString.equalsIgnoreCase(norm))
            .toRight(s"unknown div style '$token'; known: ${values.map(_.name).mkString(", ")}")

    def parseOrThrow(token: String): DivStyle =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[DivStyle] with
        def shortName = values.map(_.name).mkString("|")

        def read(strs: Seq[String]): Either[String, DivStyle] =
            strs.lastOption.map(parse).getOrElse(Left("div style requires a value"))

case class ExecPolicy(alu: AluStyle, mul: MulStyle, div: DivStyle):
    def name: String = s"${alu.name}:${mul.name}:${div.name}"

object ExecPolicy:
    val baseline: ExecPolicy = ExecPolicy(AluStyle.Fast, MulStyle.DeepPipe, DivStyle.Restoring1b)

    given ReadWriter[ExecPolicy] = readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, ExecPolicy] =
        token.trim.split(":", -1) match
            case Array(a, m, d) =>
                for
                    alu <- AluStyle.parse(a)
                    mul <- MulStyle.parse(m)
                    div <- DivStyle.parse(d)
                yield ExecPolicy(alu, mul, div)
            case _ => Left(s"invalid exec policy '$token', expected alu:mul:div")

    def parseOrThrow(token: String): ExecPolicy =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[ExecPolicy] with
        def shortName = "alu:mul:div"

        def read(strs: Seq[String]): Either[String, ExecPolicy] =
            strs.lastOption.map(parse).getOrElse(Left("exec policy requires a value"))
