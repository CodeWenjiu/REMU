package nzea_core.back.mem

import java.lang.foreign.Arena

import me.jiuyang.zaozi.*
import me.jiuyang.zaozi.default.{*, given}
import me.jiuyang.zaozi.reftpe.*
import me.jiuyang.zaozi.valuetpe.*
import nzea_rtl.stdlib.*
import org.llvm.mlir.scalalib.capi.ir.{Block, Context}

/** Store responses share one tag because only the outstanding count matters. The high bit keeps delayed ACKs disjoint
  * from load data even after the load allocator wraps.
  */
object DbusUser:

    val tagWidth: Int = 6
    val loadBits: Int = tagWidth - 1
    val storeTag: Int = 1 << loadBits

    object Layout extends Encoding.Aggregate:
        val fields: Seq[(String, Int)] = Seq("tag" -> tagWidth)

    def userWidth: Int = Layout.width

    def pack[T <: Referable[UInt]](tag: T)(using
        Arena,
        Context,
        Block,
        sourcecode.File,
        sourcecode.Line,
        sourcecode.Name.Machine,
        InstanceContext
    ): Node[UInt] = Node(tag.asBits).pad(userWidth).asUInt

    def tagOf[T <: Referable[UInt]](user: T)(using
        Arena,
        Context,
        Block,
        sourcecode.File,
        sourcecode.Line,
        sourcecode.Name.Machine,
        InstanceContext
    ): Node[UInt] = Layout.read("tag", user)
