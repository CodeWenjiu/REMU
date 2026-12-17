package nzea_cache.config

import mainargs.TokensReader
import nzea_rtl.stdlib.{log2Ceil, SyncRamPorts}

/** Which way a full set victimizes: what the replacement state answers with when no way is free. */
enum Replacement(val name: String):
    case Plru extends Replacement("plru")
    case Random extends Replacement("random")
    case Nmru extends Replacement("nmru")

object Replacement:

    given upickle.default.ReadWriter[Replacement] =
        upickle.default.readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, Replacement] =
        token.trim.toLowerCase match
            case "plru"   => Right(Plru)
            case "random" => Right(Random)
            case "nmru"   => Right(Nmru)
            case other    => Left(s"unknown replacement '$other'; known: plru, random, nmru")

    def parseOrThrow(token: String): Replacement =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[Replacement] with
        def shortName = "plru|random|nmru"

        def read(strs: Seq[String]): Either[String, Replacement] =
            strs.lastOption.map(parse).getOrElse(Left("replacement requires a value"))

/** What a cache's arrays are built from. A real L1 is SRAM — a macro shaped for it (few rows, short bit lines, one
  * full-clock access) — but a platform whose only macro is a deep, density-sized one can build the same cache from
  * flops instead: larger, but fast, and the control is identical, because the interface below is only a synchronous
  * read and a write.
  */
enum CacheStorageKind(val name: String):
    case Registers extends CacheStorageKind("registers")
    case Macro(ports: SyncRamPorts) extends CacheStorageKind(ports.name)

object CacheStorageKind:

    given upickle.default.ReadWriter[CacheStorageKind] =
        upickle.default.readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, CacheStorageKind] =
        SyncRamPorts.parse(token) match
            case Right(ports)                                     => Right(Macro(ports))
            case Left(_) if token.trim.toLowerCase == "registers" => Right(Registers)
            case Left(_) => Left(s"unknown storage '$token'; known: registers, 1rw, 1r1w")

    def parseOrThrow(token: String): CacheStorageKind =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[CacheStorageKind] with
        def shortName = "registers|1rw|1r1w"

        def read(strs: Seq[String]): Either[String, CacheStorageKind] =
            strs.lastOption.map(parse).getOrElse(Left("storage requires a value"))

/** The geometry's storage choice is the platform's: the control never reads and writes the storage in the same cycle,
  * so a single read-write macro port (`1rw`) fits as well as separate ones (`1r1w`).
  *
  * The storage row is `padding ## tag ## line`: the tag sits above the line, so its position is the same for every
  * geometry, and a macro-backed row is padded to whole bytes because a single-port macro is byte-strobed.
  */
enum CacheWritePolicy(val name: String):
    case WriteThrough extends CacheWritePolicy("wt")
    case WriteBack extends CacheWritePolicy("wb")

object CacheWritePolicy:

    given upickle.default.ReadWriter[CacheWritePolicy] =
        upickle.default.readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, CacheWritePolicy] =
        token.trim.toLowerCase match
            case "wt" | "write-through" => Right(WriteThrough)
            case "wb" | "write-back"    => Right(WriteBack)
            case other                  => Left(s"unknown write policy '$other'; known: wt, wb")

    def parseOrThrow(token: String): CacheWritePolicy =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

case class CacheConfig(
    sets: Int,
    ways: Int,
    lineBytes: Int,
    replacement: Replacement,
    storage: CacheStorageKind,
    writePolicy: CacheWritePolicy
):
    require(sets >= 2 && (sets & (sets - 1)) == 0, s"sets must be a power of 2 >= 2, got $sets")
    require(ways >= 2 && (ways & (ways - 1)) == 0, s"ways must be a power of 2 >= 2, got $ways")

    require(
        lineBytes >= 4 && (lineBytes & (lineBytes - 1)) == 0,
        s"lineBytes must be a power of 2 >= 4, got $lineBytes"
    )

    require(
        storage != CacheStorageKind.Macro(SyncRamPorts.OneR1RW) &&
            storage != CacheStorageKind.Macro(SyncRamPorts.OneW1RW) &&
            storage != CacheStorageKind.Macro(SyncRamPorts.TwoRW),
        s"the storage macro's port shape is one of 1rw, 1r1w, got ${storage.name}"
    )

    def indexBits: Int = log2Ceil(sets)
    def offsetBits: Int = log2Ceil(lineBytes)
    def wayBits: Int = log2Ceil(ways)
    def lineBits: Int = lineBytes * 8

    def tagBits(addrWidth: Int): Int = addrWidth - indexBits - offsetBits

    def lineBeats(dataWidth: Int): Int = lineBytes / (dataWidth / 8)

    def wordOffBits(dataWidth: Int): Int = offsetBits - log2Ceil(dataWidth / 8)

    def rowWidth(addrWidth: Int): Int =
        val bits = tagBits(addrWidth) + lineBits
        if storage == CacheStorageKind.Macro(SyncRamPorts.OneRW) then (bits + 7) / 8 * 8 else bits

    def name: String =
        val base = s"${sets}x${ways}x${lineBytes}:${replacement.name}:${storage.name}"
        if writePolicy == CacheWritePolicy.WriteThrough then base else s"$base:${writePolicy.name}"

object CacheConfig:

    given upickle.default.ReadWriter[CacheConfig] =
        upickle.default.readwriter[String].bimap(_.name, parseOrThrow)

    def parse(token: String): Either[String, CacheConfig] =
        val parts = token.trim.toLowerCase.split(":")
        def parseParts(geometry: String, replacement: String, storage: String, policy: String) =
            geometry.split("x") match
                case Array(sets, ways, lineBytes) =>
                    for
                        s <- sets.toIntOption.toRight(s"sets must be a number, got '$sets'")
                        w <- ways.toIntOption.toRight(s"ways must be a number, got '$ways'")
                        l <- lineBytes.toIntOption.toRight(s"lineBytes must be a number, got '$lineBytes'")
                        r <- Replacement.parse(replacement)
                        k <- CacheStorageKind.parse(storage)
                        p <- CacheWritePolicy.parse(policy)
                        config <- scala.util.Try(CacheConfig(s, w, l, r, k, p)).toEither.left.map(_.getMessage)
                    yield config
                case _ => Left(s"geometry wants 'setsxwaysxlineBytes', got '$geometry'")
        parts match
            case Array(g, r, s)    => parseParts(g, r, s, "wt")
            case Array(g, r, s, p) => parseParts(g, r, s, p)
            case _                 => Left(s"expected 'setsxwaysxlineBytes:replacement:storage[:wt|wb]', got '$token'")

    def parseOrThrow(token: String): CacheConfig =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    given TokensReader.Simple[CacheConfig] with
        def shortName = "setsxwaysxlineBytes:plru|random|nmru:registers|1rw|1r1w[:wt|wb]"

        def read(strs: Seq[String]): Either[String, CacheConfig] =
            strs.lastOption.map(parse).getOrElse(Left("cache requires a value"))

    def baseline(storage: CacheStorageKind): CacheConfig =
        CacheConfig(
            sets = 64,
            ways = 4,
            lineBytes = 16,
            replacement = Replacement.Plru,
            storage = storage,
            writePolicy = CacheWritePolicy.WriteThrough
        )

    def writeBack(storage: CacheStorageKind): CacheConfig =
        CacheConfig(
            sets = 64,
            ways = 4,
            lineBytes = 16,
            replacement = Replacement.Plru,
            storage = storage,
            writePolicy = CacheWritePolicy.WriteBack
        )
