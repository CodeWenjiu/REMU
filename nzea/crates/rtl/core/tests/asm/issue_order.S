    .section .text
    .globl _start
_start:
    addi x1, x0, 6
    addi x2, x1, 1
    addi x3, x0, 17
    sw   x3, 256(x0)
    lw   x4, 256(x0)
    addi x5, x0, 5
    addi x5, x0, 8
    add  x6, x4, x5
    beq  x6, x6, taken
    sw   x6, 264(x0)
    addi x5, x0, -1
taken:
#ifdef __riscv_mul
    mul  x7, x1, x2
    add  x8, x2, x5
    mul  x9, x1, x5
    mul  x10, x2, x2
    add  x11, x7, x8
    div  x12, x7, x1
    add  x13, x10, x9
    add  x14, x12, x11
#else
    add  x14, x5, x6
#endif
#if __riscv_xlen == 64
    slli x15, x14, 32
    addw x16, x15, x6
#endif
    sw   x14, 272(x0)
    lui  x17, 0x100
    lui  x18, 5
    addi x18, x18, 0x555
    sw   x18, 0(x17)
1:  j    1b
