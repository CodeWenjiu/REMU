package nzea_core.front.idu.inst

import nzea_core.back.int.AluOp
import nzea_core.isa.Srcs

private[idu] object InstF:

    private def compute(name: String, bits: String, gpr: Boolean): RVInst =
        RVInst(name, bits, None, Dispatch.alu(AluOp.Add, Srcs.NoOperand), gpr)

    private def reg(name: String, funct7: String, rs2: String, rm: String, gpr: Boolean): RVInst =
        compute(name, "b" + funct7 + rs2 + n(5) + rm + n(5) + "1010011", gpr)

    val rows = Seq(
        compute("FMADD.S", "b" + n(5) + "00" + n(18) + "1000011", false),
        compute("FMSUB.S", "b" + n(5) + "00" + n(18) + "1000111", false),
        compute("FNMSUB.S", "b" + n(5) + "00" + n(18) + "1001011", false),
        compute("FNMADD.S", "b" + n(5) + "00" + n(18) + "1001111", false),
        reg("FADD.S", "0000000", n(5), n(3), false),
        reg("FSUB.S", "0000100", n(5), n(3), false),
        reg("FMUL.S", "0001000", n(5), n(3), false),
        reg("FDIV.S", "0001100", n(5), n(3), false),
        reg("FSQRT.S", "0101100", "00000", n(3), false),
        reg("FEQ.S", "1010000", n(5), "010", true),
        reg("FLT.S", "1010000", n(5), "001", true),
        reg("FLE.S", "1010000", n(5), "000", true),
        reg("FCVT.W.S", "1100000", "00000", n(3), true),
        reg("FCVT.WU.S", "1100000", "00001", n(3), true),
        reg("FCVT.S.W", "1101000", "00000", n(3), false),
        reg("FCVT.S.WU", "1101000", "00001", n(3), false),
        reg("FSGNJ.S", "0010000", n(5), "000", false),
        reg("FSGNJN.S", "0010000", n(5), "001", false),
        reg("FSGNJX.S", "0010000", n(5), "010", false),
        reg("FMIN.S", "0010100", n(5), "000", false),
        reg("FMAX.S", "0010100", n(5), "001", false),
        reg("FMV.X.W", "1110000", "00000", "000", true),
        reg("FCLASS.S", "1110000", "00000", "001", true),
        reg("FMV.W.X", "1111000", "00000", "000", false),
        InstI.LW.copy(name = "FLW", bitPatStr = iType("010", "0000111"), gprWr = false),
        InstI.SW.copy(name = "FSW", bitPatStr = iType("010", "0100111"))
    )
