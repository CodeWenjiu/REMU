package nzea_core.middle.rf

import java.lang.foreign.Arena

import me.jiuyang.stdlib.ValidIO
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.isa.{CsrType, Irq}
import nzea_rtl.stdlib.*
import nzea_sideband.TrapReport
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

class CsrWrite(width: Int) extends Bundle:
    val csr_type = Aligned(UInt(CsrType.width))
    val data = Aligned(UInt(width))

class CsrReadPort(width: Int) extends Bundle:
    val code = Flipped(UInt(CsrType.width))
    val data = Aligned(UInt(width))

class TrapEntry(width: Int) extends Bundle:
    val epc = Aligned(UInt(width))

case class CsrFileParameter(width: Int, fp: Boolean) extends Parameter

given upickle.default.ReadWriter[CsrFileParameter] = upickle.default.macroRW

class CsrFileLayers(parameter: CsrFileParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class CsrFileIO(parameter: CsrFileParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())
    val write = Flipped(ValidIO(new CsrWrite(parameter.width)))
    val read = Aligned(new CsrReadPort(parameter.width))

    /** The device-driven `mip` lines; the CLINT drives the timer bit. */
    val irq = Flipped(UInt(32))

    val trap = Flipped(ValidIO(new TrapEntry(parameter.width)))
    val mret = Flipped(Bool())

    /** The CSRs a trap entry or `mret` leaves behind, for the reference model that cannot see them in a commit. */
    val trap_report = Aligned(ValidIO(new TrapReport(parameter.width)))

    /** The pending line the retire boundary may take, the address it enters, and the address `mret` returns to. */
    val fp_enabled = Option.when(parameter.fp)(Aligned(Bool()))
    val fp_dirty = Option.when(parameter.fp)(Flipped(Bool()))
    val illegal = Option.when(parameter.fp)(Flipped(Bool()))
    val irq_take = Aligned(Bool())
    val trap_target = Aligned(UInt(parameter.width))
    val mepc = Aligned(UInt(parameter.width))

class CsrFileProbe(parameter: CsrFileParameter) extends DVBundle[CsrFileParameter, CsrFileLayers](parameter)

/** Machine-mode CSRs: written at commit, read combinationally by code while the instruction issues. The address→code
  * mapping is the level's above ([[Rf]]), so the file reads what the reader resolved.
  *
  * Storage only, like the register file: a read answers what the file holds, and the write lands at the end of its
  * cycle. Anything younger — the write the retiring instruction makes this cycle, the writer still in flight — is the
  * forwarding network's to offer, not this file's.
  *
  * `mip` carries only the device lines: the timer bit is [[CsrFileIO.irq]] itself, so a read sees the line as it is
  * this cycle and software cannot clear it. A trap writes `mepc`, `mcause` and the `mstatus` stack after the retiring
  * instruction's own CSR write; `mret` unwinds the stack. `mstatus` resets to 0x1800 (MPP = M), the rest to zero.
  */
@generator
object CsrFile extends Generator[CsrFileParameter, CsrFileLayers, CsrFileIO, CsrFileProbe]:
    override def moduleName(parameter: CsrFileParameter): String = "CsrFile"

    def architecture(parameter: CsrFileParameter) =
        val io = summon[Interface[CsrFileIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val width = parameter.width
        val mstatus = RegInit(0x1800.U(width))
        val mtvec = RegInit(0.U(width))
        val mepc = RegInit(0.U(width))
        val mcause = RegInit(0.U(width))
        val mscratch = RegInit(0.U(width))
        val mie = RegInit(0.U(width))

        when(io.write.valid & (io.write.bits.csr_type =/= CsrType.None.lit.U(CsrType.width))) {
            when(io.write.bits.csr_type === CsrType.Mstatus.lit.U(CsrType.width)) { mstatus := io.write.bits.data }
            when(io.write.bits.csr_type === CsrType.Mtvec.lit.U(CsrType.width)) { mtvec := io.write.bits.data }
            when(io.write.bits.csr_type === CsrType.Mepc.lit.U(CsrType.width)) { mepc := io.write.bits.data }
            when(io.write.bits.csr_type === CsrType.Mcause.lit.U(CsrType.width)) { mcause := io.write.bits.data }
            when(io.write.bits.csr_type === CsrType.Mscratch.lit.U(CsrType.width)) { mscratch := io.write.bits.data }
            when(io.write.bits.csr_type === CsrType.Mie.lit.U(CsrType.width)) { mie := io.write.bits.data }
        }

        val stored: Referable[UInt] = muxCase(
            0.U(width),
            Seq(
                (io.read.code === CsrType.Mstatus.lit.U(CsrType.width), mstatus),
                (io.read.code === CsrType.Mtvec.lit.U(CsrType.width), mtvec),
                (io.read.code === CsrType.Mepc.lit.U(CsrType.width), mepc),
                (io.read.code === CsrType.Mcause.lit.U(CsrType.width), mcause),
                (io.read.code === CsrType.Mscratch.lit.U(CsrType.width), mscratch),
                (io.read.code === CsrType.Mie.lit.U(CsrType.width), mie),
                (io.read.code === CsrType.Mip.lit.U(CsrType.width), io.irq.asBits.pad(width).asUInt)
            )
        )
        io.read.data := stored

        val full: BigInt = (BigInt(1) << width) - 1
        val mieMask: BigInt = 0x8
        val mpieMask: BigInt = 0x80
        val mppMask: BigInt = 0x1800
        val statusKeep: BigInt = full ^ (mieMask | mpieMask | mppMask)
        val pcMask: BigInt = full ^ 3

        def committed(code: CsrType, current: Referable[UInt]): Node[Bits] =
            val writing = io.write.valid & (io.write.bits.csr_type === code.lit.U(CsrType.width))
            Node(writing ? (io.write.bits.data.asBits, current.asBits))

        val committedStatus = committed(CsrType.Mstatus, mstatus)
        val statusBits: Node[Bits] = if parameter.fp then
            val current = Node(mstatus.asBits)
            io.fp_enabled.get := current.bits(14, 13).asUInt =/= 0.U(2)
            val dirty = Node(committedStatus | BigInt("80006000", 16).B(width))
            when(io.fp_dirty.get) { mstatus := dirty.asUInt }
            Node(io.fp_dirty.get ? (dirty, committedStatus))
        else committedStatus
        val illegal: Referable[Bool] = if parameter.fp then io.illegal.get else false.B
        val mieBits: Node[Bits] = committed(CsrType.Mie, mie)
        val mtvecBits: Node[Bits] = committed(CsrType.Mtvec, mtvec)
        val irqBits: Node[Bits] = Node(io.irq.asBits)

        val statusMie = statusBits.bit(3)
        val statusMpie = statusBits.bit(7)
        val enabled = statusMie & mieBits.bit(Irq.Mtip) & irqBits.bit(Irq.Mtip)
        io.irq_take := enabled

        val vectored: Referable[Bool] = mtvecBits.bits(1, 0).asUInt === 1.U(2)
        val base: Node[Bits] = Node(mtvecBits & pcMask.B(width))
        val vectoredTarget = prefixAdder(base.asUInt, (4 * Irq.Mtip).U(width), false.B, width)
        io.trap_target := (vectored & !illegal) ? (vectoredTarget, base.asUInt)
        io.mepc := mepc

        def statusAfter(mieNext: Referable[Bool], mpieNext: Referable[Bool], mpp: Int): Node[Bits] =
            val cleared: Node[Bits] = Node(statusBits & statusKeep.B(width))
            val mieField: Referable[Bits] = mieNext ? (mieMask.B(width), 0.B(width))
            val mpieField: Referable[Bits] = mpieNext ? (mpieMask.B(width), 0.B(width))
            Node(cleared | mieField | mpieField | (BigInt(mpp) << 11).B(width))

        val trapStatus: Node[Bits] = statusAfter(false.B, statusMie, 3)
        val mretStatus: Node[Bits] = statusAfter(statusMpie, true.B, 3)

        val alignedTrapEpc: Node[UInt] = Node((Node(io.trap.bits.epc.asBits) & pcMask.B(width)).asUInt)
        val trapCause: Referable[UInt] = illegal ? (2.U(width), Irq.mtipCause(width).U(width))
        io.trap_report.valid := io.trap.valid | io.mret
        io.trap_report.bits.mepc := io.trap.valid ? (alignedTrapEpc, mepc)
        io.trap_report.bits.mcause := io.trap.valid ? (trapCause, mcause)
        io.trap_report.bits.mstatus := io.trap.valid ?
            (trapStatus.asUInt, (io.mret ? (mretStatus.asUInt, mstatus)))
        io.trap_report.bits.is_mret := io.mret

        when(io.trap.valid) {
            mepc := (Node(io.trap.bits.epc.asBits) & pcMask.B(width)).asUInt
            mcause := trapCause
            mstatus := trapStatus.asUInt
        }
        when(io.mret) { mstatus := mretStatus.asUInt }
