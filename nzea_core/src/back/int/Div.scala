package nzea_core.back.int

import java.lang.foreign.Arena

import me.jiuyang.stdlib.Valid
import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.CoreConfig
import nzea_core.back.{ExecSlot, FuView}
import nzea_core.isa.Isa
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

class DivInput(config: CoreConfig) extends Bundle:
    val opA = Aligned(UInt(config.width))
    val opB = Aligned(UInt(config.width))
    val op = Aligned(UInt(DivOp.set(config.isa).width))

object DivInput:

    given FuView[DivInput] with

        def view(u: Referable[ExecSlot], config: CoreConfig)(using
            Arena,
            Context,
            Block,
            sourcecode.File,
            sourcecode.Line,
            sourcecode.Name.Machine,
            InstanceContext,
            TypeImpl
        ): Wire[DivInput] =
            val in = Wire(new DivInput(config))
            in.opA := u.src.ref(0)
            in.opB := u.src.ref(1)
            in.op := Encoding.take(IntOp.set(config.isa).payload(u.op), DivOp.set(config.isa).width)
            in

case class DivParameter(isa: Isa, defaultPc: Long, style: DivStyle) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)

given upickle.default.ReadWriter[DivParameter] = upickle.default.macroRW

class DivLayers(parameter: DivParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class DivIO(parameter: DivParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())
    val start = Flipped(Bool())
    val kill = Flipped(Bool())
    val in = Flipped(new DivInput(parameter.config))
    val done = Aligned(Bool())
    val data = Aligned(UInt(parameter.config.width))

class DivProbe(parameter: DivParameter) extends DVBundle[DivParameter, DivLayers](parameter)

/** Multi-cycle restoring divider: one shift, one borrow scan and one conditional subtract per cycle over the operands'
  * magnitudes — the legacy `DIV` FU's FSM (tag `legacy-baseline`), rebuilt on today's issue/done contract, with the
  * arithmetic rearranged so the iteration holds one carry network instead of a comparator chained into a subtractor.
  *
  * The loop's operands are latched at issue — the divisor's magnitude, the two signs and the op the result will be read
  * under — so nothing in the iteration waits on operand decode. The sign fix and the op select are deferred to the
  * completion cycle and run on the loop's registered raw pair, so the iteration and the result select never share a
  * path: the loop's worst path is shift, borrow, mux.
  *
  * RISC-V's special cases (a zero divisor and signed overflow) skip the loop.
  *
  * The word forms ([[DivOp]]'s block of them, only where the registers are 64 bits wide) divide the low 32 bits with
  * that width's own sign rules; the XLEN-wide loop over operands extended the same way produces that low word, and each
  * special case answers with the word's extension.
  */
@generator
object Div extends Generator[DivParameter, DivLayers, DivIO, DivProbe]:
    override def moduleName(parameter: DivParameter): String = "Div"

    def architecture(parameter: DivParameter) =
        val io = summon[Interface[DivIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val width = parameter.config.width
        val ops = DivOp.set(parameter.config.isa)
        val hasWord = ops.contains(DivOp.Divw)
        val countWidth = log2Ceil(width + 1)

        val sIdle = 0.U(2)
        val sCalc = 1.U(2)
        val sDone = 2.U(2)
        val sPrep = 3.U(2)

        def negate(x: Referable[UInt]): Node[UInt] =
            val xBits: Node[Bits] = Node(x.asBits)
            prefixAdder((~xBits).asUInt, BigInt(0).U(width), true.B, width)

        val u = io.in
        val aBits: Node[Bits] = Node(u.opA.asBits)
        val bBits: Node[Bits] = Node(u.opB.asBits)

        def is(v: DivOp): Node[Bool] = u.op === v.lit.U(ops.width)
        val wordSigned: Referable[Bool] = if hasWord then (is(DivOp.Divw) | is(DivOp.Remw)) else false.B
        val signed: Referable[Bool] = is(DivOp.Div) | is(DivOp.Rem) | wordSigned
        val isWord: Referable[Bool] = if hasWord then (wordSigned | is(DivOp.Divuw) | is(DivOp.Remuw)) else false.B

        def wordIn(v: Node[Bits]): Node[UInt] =
            val low: Node[Bits] = v.bits(31, 0)
            val signExtended: Node[Bits] = fill(width - 32, low.bit(31)) ## low
            (wordSigned ? (signExtended, BigInt(0).B(width - 32) ## low)).asUInt

        val aIn: Node[UInt] = if hasWord then (isWord ? (wordIn(aBits), aBits.asUInt)) else aBits.asUInt
        val bIn: Node[UInt] = if hasWord then (isWord ? (wordIn(bBits), bBits.asUInt)) else bBits.asUInt

        val aNeg: Node[Bool] = Node(aIn.asBits).bit(width - 1)
        val bNeg: Node[Bool] = Node(bIn.asBits).bit(width - 1)

        val aAbs: Node[UInt] = aNeg ? (negate(aIn), aIn)
        val bAbs: Node[UInt] = bNeg ? (negate(bIn), bIn)
        val dividend: Node[UInt] = signed ? (aAbs, aIn)
        val divisor: Referable[UInt] = signed ? (bAbs, bIn)

        // The two special cases are mutually exclusive (the divisor cannot be both zero and minus one) and both answer
        // without running the loop.
        val divByZero = bIn === 0.U(width)
        val allOnes: Referable[UInt] = ((BigInt(1) << width) - 1).U(width)
        val minInt: Referable[UInt] = (BigInt(1) << (width - 1)).U(width)
        val overflow = signed & (aIn === minInt) & (bIn === allOnes)

        def byZero(v: DivOp): Referable[UInt] = v match
            case DivOp.Div | DivOp.Divu | DivOp.Divw | DivOp.Divuw => allOnes
            case DivOp.Rem | DivOp.Remu | DivOp.Remw | DivOp.Remuw => aIn

        def onOverflow(v: DivOp): Referable[UInt] = v match
            case DivOp.Div | DivOp.Divw   => minInt
            case DivOp.Divu | DivOp.Divuw => allOnes
            case DivOp.Rem | DivOp.Remw   => 0.U(width)
            case DivOp.Remu | DivOp.Remuw => aIn

        val special = divByZero | overflow
        val specialValue: Node[UInt] = divByZero ? (
            mux1H(u.op, ops.variants.map(byZero), width),
            mux1H(u.op, ops.variants.map(onOverflow), width)
        )

        val state = RegInit(sIdle)
        val count = Reg(UInt(countWidth))
        val rq = Reg(UInt(2 * width))
        val divReg = Reg(UInt(width))
        val opReg = Reg(UInt(ops.width))
        val quoNeg = Reg(Bool())
        val remNeg = Reg(Bool())
        val specialReg = Reg(Bool())
        val specialValueReg = Reg(UInt(width))

        def clz(x: Node[Bits]): Referable[UInt] =
            muxCase(
                (width - 1).U(countWidth),
                (width - 1 to 0 by -1).map(i => (x.bit(i), (width - 1 - i).U(countWidth)))
            )

        def fsm(): Unit =
            parameter.style match
                case DivStyle.Restoring1b =>
                    val last = count === (width - 1).U(countWidth)
                    when(io.kill) {
                        state := sIdle
                    }.otherwise {
                        when(state === sIdle) {
                            when(io.start) {
                                divReg := divisor
                                opReg := u.op
                                quoNeg := signed & (aNeg ^ bNeg)
                                remNeg := signed & aNeg
                                specialReg := special
                                specialValueReg := specialValue
                                rq := (BigInt(0).B(width) ## dividend.asBits).asUInt
                                count := 0.U(countWidth)
                                state := special ? (sDone, sCalc)
                            }
                        }
                        when(state === sCalc) {
                            val shifted: Node[UInt] = (rq.asBits << 1).bits(2 * width - 1, 0).asUInt
                            val remHi: Node[UInt] = Node(shifted.asBits).bits(2 * width - 1, width).asUInt
                            val (difference, borrow) = prefixSub(remHi, divReg, width)
                            val newRem: Node[UInt] = borrow ? (remHi, difference)
                            val shiftedLow: Node[Bits] = Node(shifted.asBits).bits(width - 1, 1)
                            val newRq: Node[UInt] = (newRem.asBits ## shiftedLow ## (!borrow).asBits).asUInt
                            rq := newRq
                            count := addWrap(count, 1.U(countWidth), countWidth)
                            when(last) { state := sDone }
                        }
                        when(state === sDone) {
                            state := sIdle
                        }
                    }

                case DivStyle.EarlyOut =>
                    val last = count === (width - 1).U(countWidth)
                    val curDiv: Node[UInt] = Node(rq.asBits).bits(width - 1, 0).asUInt
                    val trivial = lessThan(curDiv, divReg, width)
                    val shift = clz(Node(curDiv.asBits))
                    val shiftSel = Node(shift.asBits).bits(log2Ceil(width) - 1, 0).asUInt
                    val shiftedDividend: Node[UInt] =
                        muxTree(shiftSel, (0 until width).map(i => (curDiv.asBits << i).bits(width - 1, 0).asUInt))
                    when(io.kill) {
                        state := sIdle
                    }.otherwise {
                        when(state === sIdle) {
                            when(io.start) {
                                divReg := divisor
                                opReg := u.op
                                quoNeg := signed & (aNeg ^ bNeg)
                                remNeg := signed & aNeg
                                specialReg := special
                                specialValueReg := specialValue
                                rq := (BigInt(0).B(width) ## dividend.asBits).asUInt
                                count := 0.U(countWidth)
                                state := special ? (sDone, sPrep)
                            }
                        }
                        when(state === sPrep) {
                            rq := trivial ? (
                                (curDiv.asBits ## BigInt(0).B(width)).asUInt,
                                (BigInt(0).B(width) ## shiftedDividend.asBits).asUInt
                            )
                            count := shift
                            state := trivial ? (sDone, sCalc)
                        }
                        when(state === sCalc) {
                            val shifted: Node[UInt] = (rq.asBits << 1).bits(2 * width - 1, 0).asUInt
                            val remHi: Node[UInt] = Node(shifted.asBits).bits(2 * width - 1, width).asUInt
                            val (difference, borrow) = prefixSub(remHi, divReg, width)
                            val newRem: Node[UInt] = borrow ? (remHi, difference)
                            val shiftedLow: Node[Bits] = Node(shifted.asBits).bits(width - 1, 1)
                            val newRq: Node[UInt] = (newRem.asBits ## shiftedLow ## (!borrow).asBits).asUInt
                            rq := newRq
                            count := addWrap(count, 1.U(countWidth), countWidth)
                            when(last) { state := sDone }
                        }
                        when(state === sDone) {
                            state := sIdle
                        }
                    }

                case DivStyle.Radix4 =>
                    val steps = width / 2
                    val last = count === (steps - 1).U(countWidth)
                    val div3Reg = Reg(UInt(width + 2))
                    val curDiv: Node[UInt] = Node(rq.asBits).bits(width - 1, 0).asUInt
                    val trivial = lessThan(curDiv, divReg, width)
                    val rawShift = clz(Node(curDiv.asBits))
                    val shiftPairs = Node(rawShift.asBits).bits(log2Ceil(width) - 1, 1).asUInt
                    val shiftedDividend: Node[UInt] =
                        muxTree(
                            shiftPairs,
                            (0 until steps).map(i => (curDiv.asBits << (2 * i)).bits(width - 1, 0).asUInt)
                        )
                    val div1Prep: Node[UInt] = (0.B(2) ## divReg.asBits).asUInt
                    val div2Prep: Node[UInt] = (0.B(1) ## divReg.asBits ## 0.B(1)).asUInt
                    val div3Prep: Node[UInt] = prefixAdder(div1Prep, div2Prep, false.B, width + 2)

                    when(io.kill) {
                        state := sIdle
                    }.otherwise {
                        when(state === sIdle) {
                            when(io.start) {
                                divReg := divisor
                                opReg := u.op
                                quoNeg := signed & (aNeg ^ bNeg)
                                remNeg := signed & aNeg
                                specialReg := special
                                specialValueReg := specialValue
                                rq := (BigInt(0).B(width) ## dividend.asBits).asUInt
                                count := 0.U(countWidth)
                                state := special ? (sDone, sPrep)
                            }
                        }
                        when(state === sPrep) {
                            div3Reg := div3Prep
                            rq := trivial ? (
                                (curDiv.asBits ## BigInt(0).B(width)).asUInt,
                                (BigInt(0).B(width) ## shiftedDividend.asBits).asUInt
                            )
                            count := (0.B(2) ## shiftPairs.asBits).asUInt
                            state := trivial ? (sDone, sCalc)
                        }
                        when(state === sCalc) {
                            val rqBits = Node(rq.asBits)
                            val remExt: Node[UInt] = rqBits.bits(2 * width - 1, width - 2).asUInt
                            val div1: Node[UInt] = (0.B(2) ## divReg.asBits).asUInt
                            val div2: Node[UInt] = (0.B(1) ## divReg.asBits ## 0.B(1)).asUInt
                            val (d1, b1) = prefixSub(remExt, div1, width + 2)
                            val (d2, b2) = prefixSub(remExt, div2, width + 2)
                            val (d3, b3) = prefixSub(remExt, div3Reg, width + 2)
                            val newRem: Referable[UInt] = muxCase(
                                Node(remExt.asBits).bits(width - 1, 0).asUInt,
                                Seq(
                                    (!b3, Node(d3.asBits).bits(width - 1, 0).asUInt),
                                    (!b2, Node(d2.asBits).bits(width - 1, 0).asUInt),
                                    (!b1, Node(d1.asBits).bits(width - 1, 0).asUInt)
                                )
                            )
                            val qBits: Referable[UInt] = muxCase(
                                0.U(2),
                                Seq((!b3, 3.U(2)), (!b2, 2.U(2)), (!b1, 1.U(2)))
                            )
                            val lowShift: Node[Bits] = rqBits.bits(width - 3, 0)
                            rq := (newRem.asBits ## lowShift ## qBits.asBits).asUInt
                            count := addWrap(count, 1.U(countWidth), countWidth)
                            when(last) { state := sDone }
                        }
                        when(state === sDone) {
                            state := sIdle
                        }
                    }

        fsm()

        /** The completion cycle's fixup: the loop's raw magnitude pair, sign and op interpretation applied here, one
          * cycle after the loop — never on the iteration's path.
          */
        def fixup(): Unit =
            val quoAbs: Node[UInt] = Node(rq.asBits).bits(width - 1, 0).asUInt
            val remAbs: Node[UInt] = Node(rq.asBits).bits(2 * width - 1, width).asUInt
            val quo: Node[UInt] = quoNeg ? (negate(quoAbs), quoAbs)
            val rem: Node[UInt] = remNeg ? (negate(remAbs), remAbs)

            def result(v: DivOp): Referable[UInt] = v match
                case DivOp.Div | DivOp.Divw   => quo
                case DivOp.Divu | DivOp.Divuw => quoAbs
                case DivOp.Rem | DivOp.Remw   => rem
                case DivOp.Remu | DivOp.Remuw => remAbs

            val fixed: Node[UInt] = mux1H(opReg, ops.variants.map(result), width)
            val selected: Node[UInt] = specialReg ? (specialValueReg, fixed)
            val out: Node[UInt] =
                if hasWord then
                    val opR = opReg
                    val isWordReg =
                        (opR === DivOp.Divw.lit.U(ops.width)) | (opR === DivOp.Remw.lit.U(ops.width)) |
                            (opR === DivOp.Divuw.lit.U(ops.width)) | (opR === DivOp.Remuw.lit.U(ops.width))
                    val selectedBits: Node[Bits] = Node(selected.asBits)
                    val word: Node[UInt] =
                        (fill(width - 32, selectedBits.bit(31)) ## selectedBits.bits(31, 0)).asUInt
                    isWordReg ? (word, selected)
                else selected
            io.data := out

            io.done := (state === sDone) & !io.kill

        fixup()
