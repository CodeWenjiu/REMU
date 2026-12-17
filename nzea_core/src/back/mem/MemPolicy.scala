package nzea_core.back.mem

import mainargs.TokensReader
import upickle.default.{readwriter, ReadWriter}

case class MemPolicy(storeBufferDepth: Int, lsuFormatInLsu: Boolean):

    require(
        storeBufferDepth == 0 || (storeBufferDepth >= 2 && (storeBufferDepth & (storeBufferDepth - 1)) == 0),
        s"storeBufferDepth must be 0 or a power of two >= 2, got $storeBufferDepth"
    )

    def name: String = s"sb$storeBufferDepth:${if lsuFormatInLsu then "lsu" else "cq"}"

object MemPolicy:
    val baseline: MemPolicy = MemPolicy(storeBufferDepth = 0, lsuFormatInLsu = false)

    given ReadWriter[MemPolicy] = readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, MemPolicy] =
        token.trim.toLowerCase.split(":", -1) match
            case Array(sb, fmt) if sb.startsWith("sb") =>
                for
                    depth <- sb.stripPrefix("sb").toIntOption.toRight(s"bad store buffer depth '$sb'")
                    inLsu <- fmt match
                        case "lsu" => Right(true)
                        case "cq"  => Right(false)
                        case other => Left(s"unknown lsu format location '$other'; known: lsu, cq")
                    policy <- scala.util.Try(MemPolicy(depth, inLsu)).toEither.left.map(_.getMessage)
                yield policy
            case _ => Left(s"invalid mem policy '$token', expected sb<0|2|4>:<lsu|cq>")

    def parseOrThrow(token: String): MemPolicy =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[MemPolicy] with
        def shortName = "sb<0|2|4>:<lsu|cq>"

        def read(strs: Seq[String]): Either[String, MemPolicy] =
            strs.lastOption.map(parse).getOrElse(Left("mem policy requires a value"))
