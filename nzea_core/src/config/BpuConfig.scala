package nzea_core.config

import mainargs.TokensReader
import upickle.default.{readwriter, ReadWriter}

case class TaggedTable(entries: Int, history: Int, tag: Int):
    require(BpuConfig.tableSize(entries) && history > 0 && history <= 256 && tag >= 2 && tag <= 30)
    def name: String = s"$entries/$history/$tag"

enum BpuStrategy(val counters: Int, val targets: Int, val historyBits: Int):
    case Bimodal(phtEntries: Int, btbEntries: Int) extends BpuStrategy(phtEntries, btbEntries, 0)
    case GShare(phtEntries: Int, btbEntries: Int, history: Int) extends BpuStrategy(phtEntries, btbEntries, history)

    case Tage(phtEntries: Int, btbEntries: Int, tables: Seq[TaggedTable], counterBits: Int, usefulBits: Int)
        extends BpuStrategy(phtEntries, btbEntries, tables.lastOption.fold(0)(_.history))

    def name: String = this match
        case Bimodal(p, b)            => s"bimodal:$p:$b"
        case GShare(p, b, h)          => s"gshare:$p:$b:$h"
        case Tage(p, b, tables, c, u) => s"tage:$p:$b:$c:$u:${tables.map(_.name).mkString(",")}"

    def evidenceBits: Int = this match
        case Tage(_, _, tables, _, _) => historyBits + 2 * tables.size
        case _                        => historyBits

enum TargetPolicy:
    case Shared, Split, Conditional

case class RasConfig(depth: Int):
    require(depth > 0, s"ras depth must be > 0, got $depth")

enum TableStorage:
    case Regs, Ram

enum Predecode:
    case Off, Jal, Pair, Both

    def jal: Boolean = this == Jal || this == Both
    def pair: Boolean = this == Pair || this == Both

case class BpuPolicy(
    pht: TableStorage,
    btb: TableStorage,
    protection: Int,
    returnEntries: Int,
    predecode: Predecode,
    targets: TargetPolicy,
    hash: Boolean,
    snapshots: Int,
    ways: Int,
    pipelined: Boolean,
    speculative: Boolean,
    staged: Boolean,
    pipedFill: Boolean,
    earlyRestart: Boolean,
    ahead: Boolean,
    compactTarget: Boolean
):

    require(
        !compactTarget || targets == TargetPolicy.Conditional,
        "page-relative BTB targets require conditional branches"
    )

    require(BpuConfig.tableSize(snapshots))
    require(!pipedFill || ways > 1, "pipelined fills require a multiway BTB")
    require(!earlyRestart || staged || predecode != Predecode.Off, "early restart requires a correction source")
    require(ways == 1 || (BpuConfig.tableSize(ways) && protection == 0))
    require(protection >= 0, "BTB protection must be non-negative")
    require(returnEntries == 0 || BpuConfig.tableSize(returnEntries), "return tags need a power of two >= 2")

case class BpuConfig(strategy: BpuStrategy, ras: Option[RasConfig], policy: BpuPolicy):
    require(ras.nonEmpty || policy.returnEntries == 0, "separate return tags require a RAS")

    require(BpuConfig.tableSize(strategy.counters) && BpuConfig.tableSize(strategy.targets))
    require(policy.ways <= strategy.targets / 2, "BTB needs at least two sets")

    require(
        !(policy.pipelined || policy.staged) || strategy.isInstanceOf[BpuStrategy.Tage],
        "staged lookup and pipelined training require TAGE"
    )

    require(!policy.speculative || strategy.historyBits > 0, "speculation requires history")
    require(strategy.historyBits == 0 || policy.targets != TargetPolicy.Shared, "history requires conditional training")

    require(
        policy.targets != TargetPolicy.Conditional || ras.isEmpty || policy.returnEntries > 0,
        "conditional targets require separate return tags with a RAS"
    )

    strategy match
        case BpuStrategy.Bimodal(_, _)   => ()
        case BpuStrategy.GShare(_, _, h) => require(h > 0 && h <= 256)
        case BpuStrategy.Tage(_, _, tables, c, u) =>
            require(tables.nonEmpty && tables.zip(tables.drop(1)).forall((a, b) => a.history < b.history))
            require(c >= 2 && c <= 8 && u >= 1 && u <= 8)

    def name: String =
        val base = BpuConfig.preset(strategy, ras, policy.ways)
        val returns = if policy.returnEntries == 0 then "btb" else policy.returnEntries.toString
        val options = Seq(
            ras.map(r => s"ras:${r.depth}"),
            Option.when(policy.pht != base.pht)(s"pht:${policy.pht.toString.toLowerCase}"),
            Option.when(policy.btb != base.btb)(s"btb:${policy.btb.toString.toLowerCase}"),
            Option.when(policy.protection != base.protection)(s"protect:${policy.protection}"),
            Option.when(policy.returnEntries != base.returnEntries)(s"returns:$returns"),
            Option.when(policy.targets != base.targets)(s"targets:${policy.targets.toString.toLowerCase}"),
            Option.when(policy.ways > 1)(s"ways:${policy.ways}"),
            Option.when(policy.pipedFill)("fill:pipe"),
            Option.when(policy.earlyRestart)("restart:early"),
            Option.when(policy.ahead)("read:ahead"),
            Option.when(policy.compactTarget)("target:page"),
            Option.when(policy.staged)("lookup:staged"),
            Option.when(policy.pipelined)("train:pipe"),
            Option.when(policy.speculative)("history:spec"),
            Option.when(policy.hash)("index:xor"),
            Option.when(policy.snapshots != base.snapshots)(s"snapshots:${policy.snapshots}"),
            Option.when(policy.predecode != Predecode.Off)(s"predecode:${policy.predecode.toString.toLowerCase}")
        )
        (strategy.name +: options.flatten).mkString("+")

object BpuConfig:

    def apply(strategy: BpuStrategy, ras: Option[RasConfig]): BpuConfig =
        BpuConfig(strategy, ras, preset(strategy, ras, 1))

    val baseline = BpuConfig(BpuStrategy.Bimodal(64, 4), None)

    private def preset(strategy: BpuStrategy, ras: Option[RasConfig], ways: Int): BpuPolicy =
        val pht = strategy.counters
        val btb = strategy.targets
        BpuPolicy(
            if pht <= 64 then TableStorage.Regs else TableStorage.Ram,
            TableStorage.Ram,
            if btb <= 4 && ways == 1 then 15 else 0,
            if btb <= 4 && ras.isDefined then btb else 0,
            Predecode.Off,
            if strategy.historyBits == 0 then TargetPolicy.Shared else TargetPolicy.Split,
            false,
            8,
            ways,
            false,
            false,
            false,
            false,
            false,
            false,
            false
        )

    given ReadWriter[BpuConfig] = readwriter[String].bimap(_.name, parseOrThrow)

    private[config] def tableSize(n: Int): Boolean = n >= 2 && (n & (n - 1)) == 0

    private def size(label: String, text: String): Either[String, Int] =
        text.toIntOption.filter(tableSize).toRight(s"$label entries must be a power of two >= 2, got '$text'")

    private def options(tokens: List[String]): Either[String, Map[String, String]] =
        tokens.foldLeft[Either[String, Map[String, String]]](Right(Map.empty)) { (result, token) =>
            result.flatMap { values =>
                token.split(":", -1) match
                    case Array(key, value)
                        if Set(
                            "ras",
                            "pht",
                            "btb",
                            "protect",
                            "returns",
                            "predecode",
                            "targets",
                            "index",
                            "snapshots",
                            "ways",
                            "fill",
                            "restart",
                            "read",
                            "target",
                            "lookup",
                            "train",
                            "history"
                        )(
                            key
                        ) =>
                        Either.cond(!values.contains(key), values.updated(key, value), s"duplicate bpu option '$key'")
                    case _ => Left(s"unknown bpu option '$token'")
            }
        }

    private def storage(args: Map[String, String], key: String, preset: TableStorage): Either[String, TableStorage] =
        args.get(key) match
            case None => Right(preset)
            case Some(text) =>
                TableStorage.values.find(_.toString.equalsIgnoreCase(text)).toRight(s"$key must be regs or ram")

    def parse(token: String): Either[String, BpuConfig] =
        val parts = token.trim.toLowerCase.split("\\+", -1).toList
        def strategyOf: BpuStrategy = parts.head.split(":", -1) match
            case Array("bimodal", p, b)   => BpuStrategy.Bimodal(p.toInt, b.toInt)
            case Array("gshare", p, b, h) => BpuStrategy.GShare(p.toInt, b.toInt, h.toInt)
            case Array("tage", p, b, c, u, banks) =>
                val tables = banks
                    .split(",", -1)
                    .toSeq
                    .map(_.split("/", -1) match
                        case Array(n, h, t) => TaggedTable(n.toInt, h.toInt, t.toInt)
                        case _              => throw new IllegalArgumentException(banks)
                    )
                BpuStrategy.Tage(p.toInt, b.toInt, tables, c.toInt, u.toInt)
            case _ => throw new IllegalArgumentException(parts.head)
        try
            val strategy = strategyOf
            for
                args <- options(parts.tail)
                ras <- args.get("ras") match
                    case None => Right(None)
                    case Some(text) =>
                        text.toIntOption
                            .filter(_ > 0)
                            .map(d => Some(RasConfig(d)))
                            .toRight(s"bad ras depth '$text'")
                ways <- args
                    .getOrElse("ways", "1")
                    .toIntOption
                    .filter(n => n == 1 || tableSize(n))
                    .toRight("ways must be a power of two")
                pipedFill <- args.getOrElse("fill", "direct") match
                    case "direct" => Right(false)
                    case "pipe"   => Right(true)
                    case _        => Left("fill must be direct or pipe")
                earlyRestart <- args.getOrElse("restart", "registered") match
                    case "registered" => Right(false)
                    case "early"      => Right(true)
                    case _            => Left("restart must be registered or early")
                ahead <- args.getOrElse("read", "next") match
                    case "next"  => Right(false)
                    case "ahead" => Right(true)
                    case _       => Left("read must be next or ahead")
                compactTarget <- args.getOrElse("target", "full") match
                    case "full" => Right(false)
                    case "page" => Right(true)
                    case _      => Left("target must be full or page")
                staged <- args.getOrElse("lookup", "inline") match
                    case "inline" => Right(false)
                    case "staged" => Right(true)
                    case _        => Left("lookup must be inline or staged")
                pipelined <- args.getOrElse("train", "direct") match
                    case "direct" => Right(false)
                    case "pipe"   => Right(true)
                    case _        => Left("train must be direct or pipe")
                speculative <- args.getOrElse("history", "resolved") match
                    case "resolved" => Right(false)
                    case "spec"     => Right(true)
                    case _          => Left("history must be resolved or spec")
                base = preset(strategy, ras, ways)
                phtStorage <- storage(args, "pht", base.pht)
                btbStorage <- storage(args, "btb", base.btb)
                budget <- args.get("protect") match
                    case None => Right(base.protection)
                    case Some(text) =>
                        text.toIntOption.filter(_ >= 0).toRight("protect must be a non-negative integer")
                returns <- args.get("returns") match
                    case None                   => Right(base.returnEntries)
                    case Some(_) if ras.isEmpty => Left("returns requires ras")
                    case Some("btb")            => Right(0)
                    case Some(text)             => size("return tag", text)
                mode <- Predecode.values
                    .find(_.toString.equalsIgnoreCase(args.getOrElse("predecode", "off")))
                    .toRight("predecode must be off, jal, pair or both")
                targets <- TargetPolicy.values
                    .find(_.toString.equalsIgnoreCase(args.getOrElse("targets", base.targets.toString)))
                    .toRight("targets must be shared, split or conditional")
                hash <- args.getOrElse("index", "low") match
                    case "low" => Right(false)
                    case "xor" => Right(true)
                    case _     => Left("index must be low or xor")
                snapshots <- args.get("snapshots") match
                    case None                                   => Right(base.snapshots)
                    case Some(text) if strategy.historyBits > 0 => size("snapshot", text)
                    case _                                      => Left("snapshots require history")
            yield BpuConfig(
                strategy,
                ras,
                BpuPolicy(
                    phtStorage,
                    btbStorage,
                    budget,
                    returns,
                    mode,
                    targets,
                    hash,
                    snapshots,
                    ways,
                    pipelined,
                    speculative,
                    staged,
                    pipedFill,
                    earlyRestart,
                    ahead,
                    compactTarget
                )
            )
        catch case _: IllegalArgumentException => Left(s"invalid bpu '$token', expected $syntax")

    val syntax = "bimodal:P:B|gshare:P:B:H|tage:P:B:C:U:N/H/T[,N/H/T...][+option:value]*"

    def parseOrThrow(token: String): BpuConfig =
        parse(token).fold(error => throw new IllegalArgumentException(error), identity)

    /** The generator framework's reader: the flag takes the same token [[parse]] takes, and an absent flag (the field
      * is an `Option`) is the sequential fetch.
      */
    given TokensReader.Simple[BpuConfig] with
        def shortName = syntax

        def read(strs: Seq[String]): Either[String, BpuConfig] =
            strs.lastOption.map(parse).getOrElse(Left("bpu requires a value"))
