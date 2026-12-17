package nzea_core.back.fp

import mainargs.TokensReader
import upickle.default.{readwriter, ReadWriter}

enum FpuStyle:
    case Serial, Pipelined

    def name: String = toString.toLowerCase

object FpuStyle:
    given ReadWriter[FpuStyle] = readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, FpuStyle] =
        values
            .find(_.name.equalsIgnoreCase(token.trim))
            .toRight(s"unknown fpu style '$token'; known: ${values.map(_.name).mkString(", ")}")

    def parseOrThrow(token: String): FpuStyle =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[FpuStyle] with
        def shortName = values.map(_.name).mkString("|")

        def read(strs: Seq[String]): Either[String, FpuStyle] =
            strs.lastOption.map(parse).getOrElse(Left("fpu style requires a value"))
