package nzea_core.front

import mainargs.TokensReader
import upickle.default.{readwriter, ReadWriter}

case class FrontPolicy(ibufDepth: Int):

    require(
        ibufDepth == 0 || (ibufDepth >= 2 && (ibufDepth & (ibufDepth - 1)) == 0),
        s"ibufDepth must be 0 or a power of two >= 2, got $ibufDepth"
    )

    def decoupled: Boolean = ibufDepth > 0

    def name: String = if ibufDepth == 0 then "coupled" else s"ibuf$ibufDepth"

object FrontPolicy:
    val baseline: FrontPolicy = FrontPolicy(ibufDepth = 0)

    given ReadWriter[FrontPolicy] = readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, FrontPolicy] =
        val norm = token.trim.toLowerCase
        if norm == "coupled" || norm == "ibuf0" then Right(FrontPolicy(0))
        else if norm.startsWith("ibuf") then
            for
                depth <- norm.stripPrefix("ibuf").toIntOption.toRight(s"bad ibuf depth '$token'")
                policy <- scala.util.Try(FrontPolicy(depth)).toEither.left.map(_.getMessage)
            yield policy
        else Left(s"invalid front policy '$token', expected coupled or ibuf<2|4|8>")

    def parseOrThrow(token: String): FrontPolicy =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[FrontPolicy] with
        def shortName = "coupled|ibuf<2|4|8>"

        def read(strs: Seq[String]): Either[String, FrontPolicy] =
            strs.lastOption.map(parse).getOrElse(Left("front policy requires a value"))
