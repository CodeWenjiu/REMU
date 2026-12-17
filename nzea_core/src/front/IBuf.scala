package nzea_core.front

import java.lang.foreign.Arena

import me.jiuyang.stdlib.Decoupled
import me.jiuyang.stdlib.default.given
import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_core.config.CoreConfig
import nzea_core.front.ifu.FetchedInst
import nzea_core.isa.Isa
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

case class IBufParameter(isa: Isa, defaultPc: Long, depth: Int) extends Parameter:
    val config: CoreConfig = CoreConfig(isa, defaultPc)
    require(depth >= 2 && (depth & (depth - 1)) == 0, s"ibuf depth must be a power of two >= 2, got $depth")

given upickle.default.ReadWriter[IBufParameter] = upickle.default.macroRW

class IBufLayers(parameter: IBufParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class IBufIO(parameter: IBufParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())
    val flush = Flipped(Bool())
    val in = Flipped(Decoupled(new FetchedInst(parameter.config.width, parameter.config.isa.hasC)))
    val out = Aligned(Decoupled(new FetchedInst(parameter.config.width, parameter.config.isa.hasC)))

class IBufProbe(parameter: IBufParameter) extends DVBundle[IBufParameter, IBufLayers](parameter)

@generator
object IBuf extends Generator[IBufParameter, IBufLayers, IBufIO, IBufProbe]:
    override def moduleName(parameter: IBufParameter): String = s"IBuf_depth${parameter.depth}"

    def architecture(parameter: IBufParameter) =
        val io = summon[Interface[IBufIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)

        val depth = parameter.depth
        val ptrW = log2Ceil(depth)
        val entries = Reg(Vec(depth, new FetchedInst(parameter.config.width, parameter.config.isa.hasC)))
        val head = RegInit(0.U(ptrW))
        val tail = RegInit(0.U(ptrW))
        val count = RegInit(0.U(log2Ceil(depth + 1)))

        val empty = count === 0.U(log2Ceil(depth + 1))
        val full = count === depth.U(log2Ceil(depth + 1))

        io.out.valid := !empty
        io.out.bits.pc := entries.ref(head).pc
        io.out.bits.inst := entries.ref(head).inst
        io.out.bits.next_pc := entries.ref(head).next_pc
        io.out.bits.is_rvc.zip(entries.ref(head).is_rvc).foreach((o, e) => o := e)
        io.out.bits.pht_count := entries.ref(head).pht_count

        io.in.ready := !full
        val push = io.in.valid & !full
        val pop = !empty & io.out.ready

        when(io.flush) {
            head := 0.U(ptrW)
            tail := 0.U(ptrW)
            count := 0.U(log2Ceil(depth + 1))
        }.otherwise {
            when(push) {
                for i <- 0 until depth do when(tail === i.U(ptrW)) { entries(i) :<= io.in.bits }
                tail := addWrap(tail, 1.U(ptrW), ptrW)
            }
            when(pop) {
                head := addWrap(head, 1.U(ptrW), ptrW)
            }
            when(push & !pop) { count := addWrap(count, 1.U(log2Ceil(depth + 1)), log2Ceil(depth + 1)) }
            when(pop & !push) { count := subWrap(count, 1.U(log2Ceil(depth + 1)), log2Ceil(depth + 1)) }
        }
