package nzea_core.front.idu

import me.jiuyang.decoder.{BitPat, BitSet, TruthTable}
import nzea_core.config.CoreConfig
import nzea_core.back.CorePlan
import nzea_core.back.int.IntOp
import nzea_core.front.idu.inst.*
import nzea_core.isa.{Backend, Isa, Srcs}
import nzea_rtl.stdlib.Encoding

import scala.collection.immutable.SortedMap

/** The truth tables the decode PLA is built from: one per field of the decode output, in the order the output record
  * carries them.
  *
  * A table lists only the instructions that differ from its default, and an unmatched instruction falls back to the
  * defaults: immediate shape I, no register write or read, zero window. A zero window decodes to the int path's ALU
  * with op 0 and no source, which writes nothing, so an unknown instruction is a no-op.
  */
object DecodeTables:

    /** Names of the decode output fields; the PLA emits one field per table, in this order. */
    val FpName = "fp_op"
    val BackendName = "backend"
    val OpName = "op"
    val SrcsName = "srcs"
    val ImmTypeName = "imm_type"
    val GprWrName = "gpr_wr"

    /** The default window: no unit selected (op 0), no source, int path. */
    private val NoWindowKey = "zero"

    def all(config: CoreConfig): Seq[TruthTable] =
        val plan = CorePlan(config)
        val insts = RiscvInsts.all(config.isa)
        validate(plan, insts)
        Seq(
            backend(insts),
            window(insts, plan.intOps, plan.params.opWidth),
            srcs(insts),
            immType(insts),
            gprWr(insts)
        ) ++ Option.when(config.isa.hasF) {
            val rows = InstF.rows
            TruthTable(
                FpName,
                rows.map(i => i.pattern -> i.name),
                NoWindowKey,
                encode(rows.map(_.name).zipWithIndex :+ (NoWindowKey -> 31), 5)
            )
        }

    private[idu] def validate(plan: CorePlan, insts: Seq[RVInst]): Unit =
        val patterns = insts.map(i => i -> i.pattern.terms.head)
        for ((inst, bits), index) <- patterns.zipWithIndex do
            require(inst.dispatch.encodable(plan.params.config.isa), s"no execution unit for ${inst.name}")
            val code = inst.dispatch.window(plan.intOps)
            require(BigInt(code).bitLength <= plan.params.opWidth, s"op field overflow for ${inst.name}")
            for (other, prev) <- patterns.take(index) do
                val differing = (bits.value ^ prev.value) & bits.mask & prev.mask
                require(differing != 0, s"overlapping decode rows: ${other.name} and ${inst.name}")

    private def backend(insts: Seq[RVInst]): TruthTable =
        TruthTable(
            BackendName,
            insts.filter(_.dispatch.backend != Backend.INT).map(i => i.pattern -> i.dispatch.backend.toString),
            Backend.INT.toString,
            encode(Backend.values.toSeq.map(b => b.toString -> b.lit), Backend.width)
        )

    /** The whole decode result of an instruction, packed by its backend against the units this configuration has. */
    private def window(insts: Seq[RVInst], ops: Encoding.UnionSet[IntOp, Isa], width: Int): TruthTable =
        TruthTable(
            OpName,
            insts.map(i => i.pattern -> i.dispatch.name),
            NoWindowKey,
            encode(insts.map(i => i.dispatch.name -> i.dispatch.window(ops)) :+ (NoWindowKey -> 0), width)
        )

    private def srcs(insts: Seq[RVInst]): TruthTable =
        TruthTable(
            SrcsName,
            insts.flatMap(i => Option.when(i.dispatch.srcs != Srcs.NoOperand)(i.pattern -> i.dispatch.srcs.toString)),
            Srcs.NoOperand.toString,
            encode(Srcs.values.toSeq.map(s => s.toString -> s.lit), Srcs.width)
        )

    private def immType(insts: Seq[RVInst]): TruthTable =
        TruthTable(
            ImmTypeName,
            insts.flatMap(i => i.immType.map(t => i.pattern -> t.toString)),
            ImmType.I.toString,
            encode(ImmType.values.toSeq.map(t => t.toString -> t.lit), ImmType.width)
        )

    private def gprWr(insts: Seq[RVInst]): TruthTable = boolean(GprWrName, insts.filter(_.gprWr).map(_.pattern))

    private def boolean(name: String, patterns: Seq[BitSet]): TruthTable =
        TruthTable(
            name,
            patterns.map(_ -> "1"),
            "0",
            SortedMap("0" -> BitSet.n(1), "1" -> BitSet.y(1))
        )

    private def encode(entries: Seq[(String, Int)], width: Int): SortedMap[String, BitPat] =
        val mask = (BigInt(1) << width) - 1
        SortedMap.from(entries.map((key, value) => key -> BitSet.bitpat(value, mask, width)))
