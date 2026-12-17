package nzea_core.front.idu

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.isa.Isa
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

object RvcExpand:

    def expand(inst16: Referable[UInt], isa: Isa)(using
        Arena,
        Context,
        Block,
        sourcecode.File,
        sourcecode.Line,
        sourcecode.Name.Machine,
        InstanceContext
    ): Node[UInt] =
        val c = Node(inst16.asBits)
        val is64 = isa.xlen.bits == 64
        val hasF = isa.hasF

        val op = c.bits(1, 0).asUInt
        val f3 = c.bits(15, 13).asUInt
        val rd = c.bits(11, 7)
        val rs2 = c.bits(6, 2)
        val rs1p = 1.B(2) ## c.bits(9, 7)
        val rdp = 1.B(2) ## c.bits(4, 2)
        val x0 = Node(0.B(5))
        val x1 = Node(1.B(5))
        val x2 = Node(2.B(5))

        def iType(imm12: Node[Bits], rs1: Node[Bits], funct3: Int, dest: Node[Bits], opcode: Int): Node[Bits] =
            Node(imm12 ## rs1 ## funct3.B(3) ## dest ## opcode.B(7))

        def sType(imm12: Node[Bits], src2: Node[Bits], src1: Node[Bits], funct3: Int, opcode: Int): Node[Bits] =
            Node(imm12.bits(11, 5) ## src2 ## src1 ## funct3.B(3) ## imm12.bits(4, 0) ## opcode.B(7))

        def rType(
            funct7: Int,
            src2: Node[Bits],
            src1: Node[Bits],
            funct3: Int,
            dest: Node[Bits],
            opcode: Int
        ): Node[Bits] =
            Node(funct7.B(7) ## src2 ## src1 ## funct3.B(3) ## dest ## opcode.B(7))

        def bType(imm13: Node[Bits], src2: Node[Bits], src1: Node[Bits], funct3: Int): Node[Bits] =
            Node(
                imm13.bit(12).asBits ## imm13.bits(10, 5) ## src2 ## src1 ##
                    funct3.B(3) ## imm13.bits(4, 1) ## imm13.bit(11).asBits ## 0x63.B(7)
            )

        def jType(imm21: Node[Bits], dest: Node[Bits]): Node[Bits] =
            Node(
                imm21.bit(20).asBits ## imm21.bits(10, 1) ## imm21.bit(11).asBits ##
                    imm21.bits(19, 12) ## dest ## 0x6f.B(7)
            )

        val illegal = Node(0.B(32))

        // Quadrant 0 (op == 00)
        val addi4spnImm = Node(
            0.B(2) ## c.bits(10, 7) ## c.bits(12, 11) ## c.bit(5).asBits ## c.bit(6).asBits ## 0.B(2)
        )
        val cAddi4spn = (addi4spnImm.asUInt === 0.U(12)) ? (illegal, iType(addi4spnImm, x2, 0, rdp, 0x13))
        val lwImm = Node(0.B(5) ## c.bit(5).asBits ## c.bits(12, 10) ## c.bit(6).asBits ## 0.B(2))
        val ldImm = Node(0.B(4) ## c.bits(6, 5) ## c.bits(12, 10) ## 0.B(3))
        val cLw = iType(lwImm, rs1p, 2, rdp, 0x03)
        val cFlwOrLd =
            if is64 then iType(ldImm, rs1p, 3, rdp, 0x03)
            else if hasF then iType(lwImm, rs1p, 2, rdp, 0x07)
            else illegal
        val cSw = sType(lwImm, rdp, rs1p, 2, 0x23)
        val cFswOrSd =
            if is64 then sType(ldImm, rdp, rs1p, 3, 0x23)
            else if hasF then sType(lwImm, rdp, rs1p, 2, 0x27)
            else illegal

        val q0 = muxTree(f3, Seq(cAddi4spn, illegal, cLw, cFlwOrLd, illegal, illegal, cSw, cFswOrSd))

        // Quadrant 1 (op == 01)
        val ciImm = Node(fill(7, c.bit(12)) ## c.bits(6, 2))
        val cAddi = iType(ciImm, rd, 0, rd, 0x13)
        val jOff = Node(
            fill(10, c.bit(12)) ## c.bit(8).asBits ## c.bits(10, 9) ## c.bit(6).asBits ##
                c.bit(7).asBits ## c.bit(2).asBits ## c.bit(11).asBits ## c.bits(5, 3) ## 0.B(1)
        )
        val cJalOrAddiw = if is64 then iType(ciImm, rd, 0, rd, 0x1b) else jType(jOff, x1)
        val cLi = iType(ciImm, x0, 0, rd, 0x13)
        val addi16spImm = Node(
            fill(3, c.bit(12)) ## c.bits(4, 3) ## c.bit(5).asBits ## c.bit(2).asBits ## c.bit(6).asBits ## 0.B(4)
        )
        val cAddi16sp = iType(addi16spImm, x2, 0, x2, 0x13)
        val cLui = Node(fill(15, c.bit(12)) ## c.bits(6, 2) ## rd ## 0x37.B(7))
        val cAddi16spOrLui = (rd.asUInt === 2.U(5)) ? (cAddi16sp, cLui)

        val shamt = Node((if is64 then c.bit(12).asBits else 0.B(1)) ## c.bits(6, 2))
        val cSrli = iType(Node(0.B(6) ## shamt), rs1p, 5, rs1p, 0x13)
        val cSrai = iType(Node(0x10.B(6) ## shamt), rs1p, 5, rs1p, 0x13)
        val cAndi = iType(ciImm, rs1p, 7, rs1p, 0x13)
        val aluSubOp = c.bits(6, 5).asUInt
        val alu0 = muxTree(
            aluSubOp,
            Seq(
                rType(0x20, rdp, rs1p, 0, rs1p, 0x33),
                rType(0x00, rdp, rs1p, 4, rs1p, 0x33),
                rType(0x00, rdp, rs1p, 6, rs1p, 0x33),
                rType(0x00, rdp, rs1p, 7, rs1p, 0x33)
            )
        )
        val alu1 =
            if is64 then
                muxTree(
                    aluSubOp,
                    Seq(
                        rType(0x20, rdp, rs1p, 0, rs1p, 0x3b),
                        rType(0x00, rdp, rs1p, 0, rs1p, 0x3b),
                        illegal,
                        illegal
                    )
                )
            else illegal
        val cAluReg = c.bit(12) ? (alu1, alu0)
        val cMiscAlu = muxTree(c.bits(11, 10).asUInt, Seq(cSrli, cSrai, cAndi, cAluReg))

        val cJ = jType(jOff, x0)
        val bOff = Node(
            fill(5, c.bit(12)) ## c.bits(6, 5) ## c.bit(2).asBits ## c.bits(11, 10) ## c.bits(4, 3) ## 0.B(1)
        )
        val cBeqz = bType(bOff, x0, rs1p, 0)
        val cBnez = bType(bOff, x0, rs1p, 1)

        val q1 = muxTree(f3, Seq(cAddi, cJalOrAddiw, cLi, cAddi16spOrLui, cMiscAlu, cJ, cBeqz, cBnez))

        // Quadrant 2 (op == 10)
        val cSlli = iType(Node(0.B(6) ## shamt), rd, 1, rd, 0x13)
        val lwspImm = Node(0.B(4) ## c.bits(3, 2) ## c.bit(12).asBits ## c.bits(6, 4) ## 0.B(2))
        val ldspImm = Node(0.B(3) ## c.bits(4, 2) ## c.bit(12).asBits ## c.bits(6, 5) ## 0.B(3))
        val cLwsp = iType(lwspImm, x2, 2, rd, 0x03)
        val cFlwspOrLdsp =
            if is64 then iType(ldspImm, x2, 3, rd, 0x03)
            else if hasF then iType(lwspImm, x2, 2, rd, 0x07)
            else illegal

        val rs2Zero = rs2.asUInt === 0.U(5)
        val rdZero = rd.asUInt === 0.U(5)
        val cJr = iType(Node(0.B(12)), rd, 0, x0, 0x67)
        val cMv = rType(0x00, rs2, x0, 0, rd, 0x33)
        val cEbreak = Node(0x00100073.B(32))
        val cJalr = iType(Node(0.B(12)), rd, 0, x1, 0x67)
        val cAdd = rType(0x00, rs2, rd, 0, rd, 0x33)
        val cCr = c.bit(12) ? (rs2Zero ? (rdZero ? (cEbreak, cJalr), cAdd), rs2Zero ? (cJr, cMv))

        val swspImm = Node(0.B(4) ## c.bits(8, 7) ## c.bits(12, 9) ## 0.B(2))
        val sdspImm = Node(0.B(3) ## c.bits(9, 7) ## c.bits(12, 10) ## 0.B(3))
        val cSwsp = sType(swspImm, rs2, x2, 2, 0x23)
        val cFswspOrSdsp =
            if is64 then sType(sdspImm, rs2, x2, 3, 0x23)
            else if hasF then sType(swspImm, rs2, x2, 2, 0x27)
            else illegal

        val q2 = muxTree(f3, Seq(cSlli, illegal, cLwsp, cFlwspOrLdsp, cCr, illegal, cSwsp, cFswspOrSdsp))

        muxTree(op, Seq(q0, q1, q2, illegal)).asUInt
