package nzea_core.back.fp

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_rtl.FileList
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class FpIssueParameter(style: FpuStyle) extends Parameter

given upickle.default.ReadWriter[FpIssueParameter] = upickle.default.macroRW

class FpIssueLayers(parameter: FpIssueParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class FpIssueIO(parameter: FpIssueParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())
    val flush = Flipped(Bool())
    val valid = Flipped(Bool())
    val drained = Flipped(Bool())
    val csrBusy = Flipped(Bool())
    val issue = Flipped(Bool())
    val commit = Flipped(Bool())
    val enabled = Flipped(Bool())
    val outstanding = Flipped(UInt(5))
    val op = Flipped(UInt(5))
    val inst = Flipped(UInt(32))
    val rs1 = Flipped(UInt(32))
    val csrSource = Flipped(UInt(32))
    val wb = Flipped(UInt(32))
    val ready = Aligned(Bool())
    val illegal = Aligned(Bool())
    val compute = Aligned(Bool())
    val store = Aligned(Bool())
    val csr = Aligned(Bool())
    val value = Aligned(UInt(32))
    val storeData = Aligned(UInt(32))
    val oldCsr = Aligned(UInt(32))
    val dirty = Aligned(Bool())
    val traceValid = Aligned(Bool())
    val traceWrite = Aligned(Bool())
    val traceRd = Aligned(UInt(5))
    val traceCsr = Aligned(UInt(8))

class FpIssueProbe(parameter: FpIssueParameter) extends DVBundle[FpIssueParameter, FpIssueLayers](parameter)

case class FpIssueVerilogParameter(PIPELINE: Int) extends VerilogParameter

@generator
object FpIssue
    extends VerilogWrapper[FpIssueParameter, FpIssueLayers, FpIssueIO, FpIssueProbe, FpIssueVerilogParameter]:
    override def moduleName(parameter: FpIssueParameter): String = s"FpIssue_${parameter.style.name}"
    override def verilogModuleName(parameter: FpIssueParameter): String = "FpIssue"

    def verilogParameter(parameter: FpIssueParameter): FpIssueVerilogParameter =
        FpIssueVerilogParameter(if parameter.style == FpuStyle.Pipelined then 1 else 0)

    def emit(dir: os.Path): Unit =
        val root = sys.env.get("MILL_WORKSPACE_ROOT").map(os.Path(_)).getOrElse(os.pwd)
        os.proc("nu", "-n", root / "nzea_core" / "src" / "back" / "fp" / "hardfloat.nu", dir / "FpIssue.sv").call()
        FileList.append(dir, Seq("FpIssue.sv"))
