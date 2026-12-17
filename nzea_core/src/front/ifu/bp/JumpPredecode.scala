package nzea_core.front.ifu.bp

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.Predecode
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

object JumpPredecode:

    def apply(
        mode: Predecode,
        width: Int,
        inst: Referable[UInt],
        pc: Referable[UInt],
        predictedTaken: Referable[Bool],
        accept: Referable[Bool],
        flush: Referable[Bool]
    )(using
        ClockScope,
        ResetScope,
        Arena,
        Context,
        Block,
        TypeImpl,
        sourcecode.File,
        sourcecode.Line,
        InstanceContext
    ): (Referable[Bool], Referable[UInt]) =
        val bits = Node(inst.asBits)
        val op = bits.bits(6, 0).asUInt
        val jalOffset =
            (fill(width - 20, bits.bit(31)) ## bits.bits(19, 12) ## bits.bit(20).asBits ## bits.bits(30, 21) ## 0.B(
                1
            )).asUInt
        val direct = (op === 0x6f.U(7)) & (jalOffset =/= 4.U(width))
        val (paired, pairBase) = if mode.pair then
            val pending = RegInit(false.B)
            val rd = Reg(UInt(5))
            val base = Reg(UInt(width))
            val dest = bits.bits(11, 7).asUInt
            val upper = (fill(width - 31, bits.bit(31)) ## bits.bits(30, 12)).asUInt
            val pcBits = Node(pc.asBits)
            val high = prefixAdder(pcBits.bits(width - 1, 12).asUInt, upper, false.B, width - 12)
            val auipc = (high.asBits ## pcBits.bits(11, 0)).asUInt
            when(accept) {
                pending := (op === 0x17.U(7)) & (dest =/= 0.U(5))
                rd := dest
                base := auipc
            }
            when(flush) { pending := false.B }
            val matchPair =
                pending & (op === 0x67.U(7)) & (bits.bits(14, 12).asUInt === 0.U(3)) & (bits.bits(19, 15).asUInt === rd)
            (matchPair, base)
        else (false.B, pc)
        val jump = if mode.jal then direct | paired else paired
        val offset = (fill(width - 11, bits.bit(31)) ## bits.bits(30, 20)).asUInt
        val jalTarget = if mode.jal then prefixAdder(pc, jalOffset, false.B, width) else 0.U(width)
        val pairTarget = if mode.pair then
            val sum = prefixAdder(pairBase, offset, false.B, width)
            (Node(sum.asBits).bits(width - 1, 1) ## 0.B(1)).asUInt
        else 0.U(width)
        val target =
            if mode.jal && mode.pair then direct ? (jalTarget, pairTarget)
            else if mode.jal then jalTarget
            else pairTarget
        val steer = jump & !predictedTaken
        (steer, target)
