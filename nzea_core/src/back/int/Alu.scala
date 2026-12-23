package nzea_core.back.int

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.back.{ExecSlot, FuView}
import nzea_core.config.CoreConfig
import nzea_core.isa.Isa
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class AluParameter(isa: Isa, defaultPc: Long, style: AluStyle) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)

given upickle.default.ReadWriter[AluParameter] = upickle.default.macroRW

class AluLayers(parameter: AluParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class AluInput(config: CoreConfig) extends Bundle:
    val op = Aligned(UInt(AluOp.set(config.isa).width))
    val opA = Aligned(UInt(config.width))
    val opB = Aligned(UInt(config.width))

object AluInput:

    given FuView[AluInput] with

        def view(u: Referable[ExecSlot], config: CoreConfig)(using
            Arena,
            Context,
            Block,
            sourcecode.File,
            sourcecode.Line,
            sourcecode.Name.Machine,
            InstanceContext,
            TypeImpl
        ): Wire[AluInput] =
            val in = Wire(new AluInput(config))
            in.op := Encoding.take(IntOp.set(config.isa).payload(u.op), AluOp.set(config.isa).width)
            in.opA := u.src.ref(0)
            in.opB := u.src.ref(1)
            in

class AluIO(parameter: AluParameter) extends HWBundle(parameter):
    val in = Flipped(new AluInput(parameter.config))
    val data = Aligned(UInt(parameter.config.width))
    val sum = Aligned(UInt(parameter.config.width))

class AluProbe(parameter: AluParameter) extends DVBundle[AluParameter, AluLayers](parameter)

/** Integer ALU: add/sub, the three logic ops, the three shifts and the two compares, selected by [[AluOp]]'s code, plus
  * the word forms an ISA with 64-bit registers adds.
  *
  * The operands arrive resolved — decode filled the uop's slots — so the unit selects nothing, and being combinational
  * it carries no valid: the path gates its result with the tag it issued.
  */
@generator
object Alu extends Generator[AluParameter, AluLayers, AluIO, AluProbe]:
    override def moduleName(parameter: AluParameter): String = "Alu"

    def architecture(parameter: AluParameter) =
        val io = summon[Interface[AluIO]]

        val width = parameter.config.width
        val ops = AluOp.set(parameter.config.isa)
        val hasWord = ops.contains(AluOp.Addw)
        val opBits: Node[Bits] = Node(io.in.op.asBits)
        val aBitsFull: Node[Bits] = Node(io.in.opA.asBits)
        val bBits: Node[Bits] = Node(io.in.opB.asBits)

        // Word mode: any bit of the word block being set. The shift amount is the low five bits, the operand the low
        // word zero-extended (the low bits of a sum or a left shift are the same either way, and a logical right shift
        // wants zeros above it).
        val wordWidth = 32
        val wordSel: Referable[Bool] =
            if hasWord then
                val block = opBits.bits(ops.width - 1, AluOp.baseWidth)
                block.asUInt =/= 0.U(ops.width - AluOp.baseWidth)
            else false.B
        val shamtFull: Node[Bits] = bBits.bits(log2Ceil(width) - 1, 0)
        val shamt: Node[UInt] =
            if hasWord then (wordSel ? (bBits.bits(4, 0).pad(log2Ceil(width)), shamtFull)).asUInt
            else shamtFull.asUInt
        val aBits: Node[Bits] =
            if hasWord then
                val low: Node[Bits] = aBitsFull.bits(wordWidth - 1, 0)
                wordSel ? ((fill(width - wordWidth, false.B) ## low), aBitsFull)
            else aBitsFull

        val signFill: Node[Bits] = fill(width, aBitsFull.bit(width - 1))
        val wordFill: Node[Bits] = fill(wordWidth, aBitsFull.bit(wordWidth - 1))

        val signDiff: Referable[Bool] = aBitsFull.bit(width - 1) ^ bBits.bit(width - 1)

        def reverseBits(x: Node[Bits]): Node[Bits] =
            (0 until width).map(i => x.bit(i).asBits).reduce(_ ## _)

        val (add, sub, sll, srl, sra, slt, sltu): (
            Node[UInt],
            Node[UInt],
            Node[UInt],
            Node[UInt],
            Node[UInt],
            Node[Bits],
            Node[Bits]
        ) = parameter.style match
            case AluStyle.Fast =>
                val sllF: Node[UInt] =
                    muxTree(shamt, (0 until width).map(i => (aBits.asUInt << i).asBits.bits(width - 1, 0).asUInt))
                val srlF: Node[UInt] =
                    muxTree(shamt, (0 until width).map(i => (aBits.asUInt >> i).asBits.pad(width).asUInt))
                val sraF: Node[UInt] = muxTree(
                    shamt,
                    (0 until width).map: i =>
                        val fullMask = if i == 0 then BigInt(0) else ((BigInt(1) << i) - 1) << (width - i)
                        val fillMask =
                            if hasWord then
                                val wordMask =
                                    if i == 0 || i >= wordWidth then BigInt(0)
                                    else ((BigInt(1) << i) - 1) << (wordWidth - i)
                                wordSel ? ((wordMask.U(width).asBits & wordFill), (fullMask.U(width).asBits & signFill))
                            else (fullMask.U(width).asBits & signFill)
                        ((aBits.asUInt >> i).asBits.pad(width) | fillMask).asUInt
                )
                val addF = prefixAdder(io.in.opA, io.in.opB, false.B, width)
                val subF = prefixAdder(io.in.opA, (~bBits).asUInt, true.B, width)
                val sltuF = Node(BigInt(0).B(width - 1) ## lessThan(io.in.opA, io.in.opB, width).asBits)
                val sltF = Node(
                    BigInt(0)
                        .B(width - 1) ## (signDiff ? (
                        aBits.bit(width - 1),
                        lessThan(aBits.asUInt, bBits.asUInt, width)
                    )).asBits
                )
                (addF, subF, sllF, srlF, sraF, sltF, sltuF)

            case AluStyle.Compact | AluStyle.Carry =>
                val isSll: Referable[Bool] =
                    opBits.bit(AluOp.Sll.ordinal) | (if hasWord then opBits.bit(AluOp.Sllw.ordinal) else false.B)
                val isSra: Referable[Bool] =
                    opBits.bit(AluOp.Sra.ordinal) | (if hasWord then opBits.bit(AluOp.Sraw.ordinal) else false.B)
                val shiftSign: Referable[Bool] =
                    if hasWord then wordSel ? (aBitsFull.bit(wordWidth - 1), aBitsFull.bit(width - 1))
                    else aBitsFull.bit(width - 1)
                val splitShift = parameter.style == AluStyle.Carry && !hasWord
                val fillBit: Node[Bool] = Node(if splitShift then isSra & shiftSign else !isSll & isSra & shiftSign)
                val shiftRightSrc: Node[Bits] =
                    if hasWord then
                        wordSel ? (
                            (fill(width - wordWidth, isSra & aBitsFull.bit(wordWidth - 1)) ##
                                aBitsFull.bits(wordWidth - 1, 0)),
                            aBitsFull
                        )
                    else aBitsFull
                val shiftIn: Node[Bits] = if splitShift then shiftRightSrc else isSll ? (reverseBits(aBits), shiftRightSrc)
                val shamtBits: Node[Bits] = Node(shamt.asBits)
                val stages = if splitShift then (0 until log2Ceil(width)).reverse else 0 until log2Ceil(width)
                val shiftedRight = stages.foldLeft(shiftIn) { (cur, stage) =>
                    val dist = 1 << stage
                    val next = Node(fill(dist, fillBit) ## cur.bits(width - 1, dist))
                    shamtBits.bit(stage) ? (next, cur)
                }
                val (sllC, srC) =
                    if splitShift then
                        val left = stages.foldLeft(aBits) { (cur, stage) =>
                            val dist = 1 << stage
                            val next = Node(cur.bits(width - 1 - dist, 0) ## 0.B(dist))
                            shamtBits.bit(stage) ? (next, cur)
                        }
                        (left.asUInt, shiftedRight.asUInt)
                    else (reverseBits(shiftedRight).asUInt, shiftedRight.asUInt)

                val (addC, subC, unsignedLt) =
                    if parameter.style == AluStyle.Carry then
                        val sum =
                            if width == 32 then
                                val loA = aBitsFull.bits(15, 0).pad(17).asUInt
                                val loB = bBits.bits(15, 0).pad(17).asUInt
                                val lo = addWrap(loA, loB, 17).asBits
                                val hiA = aBitsFull.bits(31, 16).asUInt
                                val hiB = bBits.bits(31, 16)
                                val withoutCarry = addWrap(hiA, hiB.asUInt, 16)
                                // Subtracting the complement folds the speculative +1 into the same carry chain.
                                val withCarry = subWrap(hiA, Node(~hiB).asUInt, 16)
                                val hi = lo.bit(16) ? (withCarry, withoutCarry)
                                (hi.asBits ## lo.bits(15, 0)).asUInt
                            else addWrap(io.in.opA, io.in.opB, width)
                        val diff = subWrap(aBitsFull.pad(width + 1).asUInt, bBits.pad(width + 1).asUInt, width + 1)
                        val bits = Node(diff.asBits)
                        (sum, bits.bits(width - 1, 0).asUInt, bits.bit(width))
                    else
                        val isSub: Referable[Bool] =
                            opBits.bit(AluOp.Sub.ordinal) | (if hasWord then opBits.bit(AluOp.Subw.ordinal)
                                                             else false.B)
                        val isCmp: Referable[Bool] = opBits.bit(AluOp.Slt.ordinal) | opBits.bit(AluOp.Sltu.ordinal)
                        val doSub: Node[Bool] = Node(isSub | isCmp)
                        val bEff: Node[UInt] = doSub ? (Node(~bBits).asUInt, io.in.opB)
                        val (addSub, carryOut) = prefixAdderCarry(io.in.opA, bEff, doSub, width)
                        (addSub, addSub, Node(!carryOut))
                val sltuC = Node(BigInt(0).B(width - 1) ## unsignedLt.asBits)
                val sltC = Node(BigInt(0).B(width - 1) ## (signDiff ? (aBitsFull.bit(width - 1), unsignedLt)).asBits)
                (addC, subC, sllC, srC, srC, sltC, sltuC)

        val signExtWord: Referable[Bits] => Node[Bits] =
            v => Node(fill(width - wordWidth, v.bit(wordWidth - 1)) ## v.bits(wordWidth - 1, 0))
        val values: Seq[Referable[Bits]] =
            Seq(
                add.asBits,
                sub.asBits,
                (aBits & bBits),
                (aBits | bBits),
                (aBits ^ bBits),
                sll.asBits,
                srl.asBits,
                sra.asBits,
                slt,
                sltu
            ) ++
                (if hasWord then Seq(add.asBits, sub.asBits, sll.asBits, srl.asBits, sra.asBits).map(signExtWord)
                 else Seq.empty)
        // The select reads the field positionally: values are in code order and a gated set only drops a trailing block
        // (see `AluOp.set`), so a variant's position in the list is the code bit that selects it.
        require(
            ops.variants.zipWithIndex.forall { case (v, i) => v.ordinal == i },
            "the flat select reads the op field positionally; a gated set must only drop a trailing block"
        )
        io.sum := add
        if parameter.style == AluStyle.Carry && !hasWord then
            val arithmetic = mux1H(opBits.bits(1, 0).asUInt, values.take(2), width)
            val logic = mux1H(opBits.bits(4, 2).asUInt, values.slice(2, 5), width)
            val cmp = mux1H(opBits.bits(9, 8).asUInt, values.drop(8), width)
            val left = opBits.bit(AluOp.Sll.ordinal)
            val right = opBits.bit(AluOp.Srl.ordinal) | opBits.bit(AluOp.Sra.ordinal)
            // A multi-hot input also exposes the reversed left result on the shared right port.
            val shifts = (fill(width, left) & sll.asBits) | (fill(width, !left & right) & srl.asBits) |
                (fill(width, left & right) & reverseBits(Node(sll.asBits)))
            io.data := (arithmetic | dontTouch(logic | cmp) | shifts).asUInt
        else io.data := mux1H(opBits.asUInt, values, width).asUInt
