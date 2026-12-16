package nzea_tile

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_rtl.bus.LiteBusRW
import nzea_rtl.stdlib.*

case class LocalRamParameter(width: Int, userWidth: Int, idWidth: Int, bytes: Int) extends Parameter:
    require(width == 32 || width == 64)
    require(bytes >= width / 4 && (bytes & (bytes - 1)) == 0)

given upickle.default.ReadWriter[LocalRamParameter] = upickle.default.macroRW

class LocalRamLayers(parameter: LocalRamParameter) extends LayerInterface(parameter):
    def layers = Seq.empty

class LocalRamIO(parameter: LocalRamParameter) extends HWBundle(parameter):
    val clock = Flipped(Clock())
    val resetN = Flipped(Reset())
    val bus = Flipped(new LiteBusRW(parameter.width, parameter.width, parameter.userWidth, parameter.idWidth))

class LocalRamProbe(parameter: LocalRamParameter) extends DVBundle[LocalRamParameter, LocalRamLayers](parameter)

@generator
object LocalRam extends Generator[LocalRamParameter, LocalRamLayers, LocalRamIO, LocalRamProbe]:
    override def moduleName(parameter: LocalRamParameter): String = s"LocalRam_${parameter.width}_${parameter.bytes}"

    def architecture(parameter: LocalRamParameter) =
        val io = summon[Interface[LocalRamIO]]
        given ClockScope = ClockScope.posedge(io.clock)
        given ResetScope = ResetScope.syncActiveLow(io.resetN)
        val width = parameter.width
        val wordBytes = width / 8
        val ram = SyncRam.instantiate(
            SyncRamParameter(width, parameter.bytes / wordBytes, SyncRamPorts.OneRW, SyncRamReadUnderWrite.ReadFirst)
        )
        val req = io.bus.req.bits
        val valid = RegInit(false.B)
        val write = Reg(Bool())
        val user = Reg(UInt(parameter.userWidth))
        val id = Reg(UInt(parameter.idWidth))
        val ready = io.resetN.asBool & (!valid | io.bus.resp.ready)
        val fire = io.bus.req.valid & ready
        val address = Node(req.addr.asBits).bits(log2Ceil(parameter.bytes) - 1, log2Ceil(wordBytes)).asUInt
        val heldAddress = Reg(UInt(log2Ceil(parameter.bytes / wordBytes)))
        ram.io.clock := io.clock
        // OneRW reads on every edge, so a stalled response must keep selecting the accepted word.
        ram.io.addr := fire ? (address, heldAddress)
        ram.io.wEn := fire & req.wen
        ram.io.wData := req.wdata
        ram.io.wMask := req.wstrb
        when(ready) { valid := io.bus.req.valid }
        when(fire) {
            heldAddress := address
            write := req.wen
            user := req.user
            id := req.id
        }
        io.bus.req.ready := ready
        io.bus.resp.valid := valid
        io.bus.resp.bits.data := write ? (0.U(width), ram.io.rData)
        io.bus.resp.bits.user := user
        io.bus.resp.bits.id := id
