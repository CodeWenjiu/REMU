package nzea_core.front.ifu

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

object IbusUser:

    val epochBits: Int = 4

    private final class Layout extends Encoding.Aggregate:

        val fields: Seq[(String, Int)] = Seq("epoch" -> epochBits)

    def layout(addrWidth: Int): Encoding.Aggregate = new Layout

    def userWidth(addrWidth: Int): Int = layout(addrWidth).width

    def pack[E <: Referable[UInt]](epoch: E)(using
        Arena,
        Context,
        Block,
        sourcecode.File,
        sourcecode.Line,
        sourcecode.Name.Machine,
        InstanceContext
    ): Node[UInt] = Node(epoch.asBits).asUInt

    def epochOf[U <: Referable[UInt]](user: U, addrWidth: Int)(using
        Arena,
        Context,
        Block,
        sourcecode.File,
        sourcecode.Line,
        sourcecode.Name.Machine,
        InstanceContext
    ): Node[UInt] = layout(addrWidth).read("epoch", user)
