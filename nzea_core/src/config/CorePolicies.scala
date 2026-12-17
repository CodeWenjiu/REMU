package nzea_core.config

import mainargs.TokensReader
import upickle.default.{readwriter, ReadWriter}

enum CsrPath:
    case PerEntry, Sideband

    def name: String = this match
        case PerEntry => "per-entry"
        case Sideband => "sideband"

object CsrPath:
    given ReadWriter[CsrPath] = readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, CsrPath] =
        val norm = token.trim.toLowerCase
        values
            .find(v => v.name == norm || v.toString.equalsIgnoreCase(norm))
            .toRight(s"unknown csr path '$token'; known: ${values.map(_.name).mkString(", ")}")

    def parseOrThrow(token: String): CsrPath =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[CsrPath] with
        def shortName = values.map(_.name).mkString("|")

        def read(strs: Seq[String]): Either[String, CsrPath] =
            strs.lastOption.map(parse).getOrElse(Left("csr path requires a value"))

case class PowerPolicy(operandIsolation: Boolean):
    def name: String = if operandIsolation then "isolate" else "none"

object PowerPolicy:
    val baseline: PowerPolicy = PowerPolicy(operandIsolation = false)

    given ReadWriter[PowerPolicy] = readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, PowerPolicy] =
        token.trim.toLowerCase match
            case "none" | "false" | "off"  => Right(PowerPolicy(false))
            case "isolate" | "true" | "on" => Right(PowerPolicy(true))
            case other                     => Left(s"unknown power policy '$other'; known: none, isolate")

    def parseOrThrow(token: String): PowerPolicy =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[PowerPolicy] with
        def shortName = "none|isolate"

        def read(strs: Seq[String]): Either[String, PowerPolicy] =
            strs.lastOption.map(parse).getOrElse(Left("power policy requires a value"))

enum IssuePolicy(val width: Int):
    case Single extends IssuePolicy(1)

    def name: String = toString.toLowerCase

object IssuePolicy:
    val baseline: IssuePolicy = Single

    given ReadWriter[IssuePolicy] = readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, IssuePolicy] =
        values
            .find(_.name.equalsIgnoreCase(token.trim))
            .toRight(s"unknown issue policy '$token'; known: ${values.map(_.name).mkString(", ")}")

    def parseOrThrow(token: String): IssuePolicy =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[IssuePolicy] with
        def shortName = values.map(_.name).mkString("|")

        def read(strs: Seq[String]): Either[String, IssuePolicy] =
            strs.lastOption.map(parse).getOrElse(Left("issue policy requires a value"))
