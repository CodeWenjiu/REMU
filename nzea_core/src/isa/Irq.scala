package nzea_core.isa

/** Machine interrupt lines in their `mie`/`mip` bit positions. */
object Irq:
    val Mtip: Int = 7
    val MtipBit: BigInt = BigInt(1) << Mtip

    /** `mcause` for an interrupt: the high bit marks it asynchronous, the low bits are the line. */
    def mtipCause(xlen: Int): BigInt = (BigInt(1) << (xlen - 1)) | Mtip
