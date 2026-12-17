package nzea_core.isa

import me.jiuyang.zaozi.{ConstructorApi, TypeImpl}
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.valuetpe.*

enum ExceptionCode(val code: Int):
    case InstAddrMisaligned extends ExceptionCode(0)
    case InstAccessFault extends ExceptionCode(1)
    case IllegalInstruction extends ExceptionCode(2)
    case Breakpoint extends ExceptionCode(3)
    case LoadAddrMisaligned extends ExceptionCode(4)
    case LoadAccessFault extends ExceptionCode(5)
    case StoreAddrMisaligned extends ExceptionCode(6)
    case StoreAccessFault extends ExceptionCode(7)
    case EcallM extends ExceptionCode(11)

object ExceptionCode:
    val width: Int = 5

class ExceptionPacket(val addrWidth: Int)(using TypeImpl, ConstructorApi) extends Bundle:
    val valid = Aligned(Bool())
    val code = Aligned(UInt(ExceptionCode.width))
    val tval = Aligned(UInt(addrWidth))
