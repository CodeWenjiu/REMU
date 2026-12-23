package nzea_core.front.idu

import java.lang.foreign.Arena

import me.jiuyang.stdlib.{Decoupled, DecoupledIO}
import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.CoreConfig
import nzea_core.back.{BpUpdate, OpWindow}
import nzea_core.front.idu.inst.ImmType
import nzea_core.front.ifu.FetchedInst
import nzea_core.isa.{Backend, CsrType, Gpr, Isa, Srcs}
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

/** What decode hands the middle: the decoded instruction — location, immediate, register indexes, the operand form that
  * says which source fills each issue slot, and the packed op.
  *
  * The values are not here. Decode stays a decode and the read happens in the middle, in the cycle the uop is issued:
  * that is the first cycle the register file holds every write the instruction must see, so the read never needs the
  * fix-up a read a cycle earlier would.
  */
class IduOut(config: CoreConfig) extends Bundle:
    val pc = Aligned(UInt(config.width))
    val next_pc = Aligned(UInt(config.width))
    val is_rvc = Option.when(config.isa.hasC)(Aligned(Bool()))
    val pht_count = Aligned(UInt(BpUpdate.phtCountBits))
    val imm = Aligned(UInt(config.width))
    val rd_index = Aligned(UInt(Gpr.indexWidth))
    val rs1_index = Aligned(UInt(Gpr.indexWidth))
    val rs2_index = Aligned(UInt(Gpr.indexWidth))
    val srcs = Aligned(UInt(Srcs.width))
    val backend = Aligned(UInt(Backend.width))
    val op = Aligned(UInt(OpWindow.width(config)))
    val csr_code = Aligned(UInt(CsrType.width))
    val fp_op = Option.when(config.isa.hasF)(Aligned(UInt(5)))
    val fp_inst = Option.when(config.isa.hasF)(Aligned(UInt(32)))

case class IduParameter(isa: Isa, defaultPc: Long) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)

given upickle.default.ReadWriter[IduParameter] = upickle.default.macroRW

class IduLayers(parameter: IduParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class IduIO(parameter: IduParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())
    val in = Flipped(Decoupled(new FetchedInst(parameter.config.width, parameter.config.isa.hasC)))
    val out = Aligned(Decoupled(new IduOut(parameter.config)))

class IduProbe(parameter: IduParameter) extends DVBundle[IduParameter, IduLayers](parameter)

@generator
object Idu extends Generator[IduParameter, IduLayers, IduIO, IduProbe]:
    override def moduleName(parameter: IduParameter): String = "Idu"

    def architecture(parameter: IduParameter) =
        val io = summon[Interface[IduIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val width = parameter.config.width
        val inst: Node[Bits] = Node(io.in.bits.inst.asBits)

        val decode = PlaPlan(DecodeTables.all(parameter.config))
        println(s"elaborating: ${decode.report}")
        val decoded = decode.decode(inst)
        val backend = decode.field(DecodeTables.BackendName, decoded)
        val op = decode.field(DecodeTables.OpName, decoded)
        val srcs = decode.field(DecodeTables.SrcsName, decoded)
        val immType = decode.field(DecodeTables.ImmTypeName, decoded)
        val gprWr = decode.flag(DecodeTables.GprWrName, decoded)

        // Both source indexes come straight from the instruction word, so nothing here waits on the PLA: which slot a value
        // lands in is the operand form's business, and the form travels beside them. The destination index stays gated
        // because it is a write address: an instruction without a destination must not name one.
        val rs1Index: Node[UInt] = inst.bits(19, 15).asUInt
        val rs2Index: Node[UInt] = inst.bits(24, 20).asUInt
        // Keep both zero masks in decode. Extracting them as ID/IS resets adds ready to the reset path.
        val rdIndex = dontTouch(gprWr ? (inst.bits(11, 7).asUInt, 0.U(Gpr.indexWidth)))

        def shape(kind: ImmType): Node[Bool] = immType.asBits.bit(kind.ordinal)
        val isI = shape(ImmType.I)
        val isS = shape(ImmType.S)
        val isB = shape(ImmType.B)
        val isU = shape(ImmType.U)
        val isJ = shape(ImmType.J)
        val isZ = shape(ImmType.Z)

        val sign = inst.bit(31) & !isZ
        val imm30_20 = isU ? (inst.bits(30, 20), fill(11, sign))
        val imm19_12 = (isU | isJ) ? (inst.bits(19, 12), fill(8, sign))
        val imm11 = (!(isB | isU | isJ) & sign) | (isB & inst.bit(7)) | (isJ & inst.bit(20))
        val imm10_5 = dontTouch((isU | isZ) ? (0.B(6), inst.bits(30, 25)))
        val imm4_1 = mux1H(
            (isZ.asBits ## (isS | isB).asBits ## (isI | isJ).asBits).asUInt,
            Seq(inst.bits(24, 21), inst.bits(11, 8), inst.bits(19, 16)),
            4
        )
        val imm0 = (isI & inst.bit(20)) | (isS & inst.bit(7)) | (isZ & inst.bit(15))
        val imm =
            (fill(width - 31, sign) ## imm30_20 ## imm19_12 ## imm11.asBits ## imm10_5 ## imm4_1 ## imm0.asBits).asUInt

        io.in.ready := io.out.ready
        io.out.valid := io.in.valid
        io.out.bits.pc := io.in.bits.pc
        io.out.bits.next_pc := io.in.bits.next_pc
        io.out.bits.is_rvc.zip(io.in.bits.is_rvc).foreach((o, i) => o := i)
        io.out.bits.pht_count := io.in.bits.pht_count
        io.out.bits.imm := imm
        io.out.bits.rd_index := rdIndex
        io.out.bits.rs1_index := rs1Index
        io.out.bits.rs2_index := rs2Index
        io.out.bits.srcs := srcs
        io.out.bits.backend := backend
        io.out.bits.op := op
        io.out.bits.fp_op.foreach(_ := decode.field(DecodeTables.FpName, decoded))
        io.out.bits.fp_inst.foreach(_ := inst.asUInt)
        io.out.bits.csr_code := CsrType.fromAddr(inst.bits(31, 20).asUInt)
