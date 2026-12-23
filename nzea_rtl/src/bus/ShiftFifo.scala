package nzea_rtl.bus

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

/** A depth-`depth` shift FIFO of `widths.size` unsigned fields: entry 0 is the head, a pop shifts every entry down one,
  * and a push lands at the tail — the slot a pop this cycle just vacated, so a pop and a push in one cycle hand over.
  */
private[bus] class ShiftFifo(depth: Int, widths: Seq[Int])(using
    ClockScope,
    ResetScope,
    Arena,
    Context,
    Block,
    sourcecode.File,
    sourcecode.Line,
    sourcecode.Name.Machine,
    InstanceContext
):
    private val cntW = log2Ceil(depth + 1)
    private val entries = widths.map(w => Seq.tabulate(depth)(_ => Reg(UInt(w))))
    private val valid = Seq.tabulate(depth)(_ => RegInit(false.B))

    val count: Reg[UInt] = RegInit(0.U(cntW))

    def nonEmpty: Referable[Bool] = valid(0)

    /** The head field `i` — meaningful only while [[nonEmpty]]. */
    def head(i: Int): Referable[UInt] = entries(i)(0)

    def full: Referable[Bool] = valid.last

    def update(push: Referable[Bool], pop: Referable[Bool], values: Seq[Referable[UInt]]): Unit =
        val resize = push ^ pop
        when(resize) {
            count := push ? (addWrap(count, 1.U(cntW), cntW), subWrap(count, 1.U(cntW), cntW))
        }
        for i <- 0 until depth do
            val prev: Referable[Bool] = if i == 0 then true.B else valid(i - 1)
            val next: Referable[Bool] = if i + 1 == depth then false.B else valid(i + 1)
            when(resize) { valid(i) := push ? (prev, next) }
            // The first free slot (or the last live one on pop) can sample before push is known.
            when(prev & (!valid(i) | pop)) {
                for f <- widths.indices do
                    val value = if i + 1 == depth then values(f) else next ? (entries(f)(i + 1), values(f))
                    entries(f)(i) := value
            }
