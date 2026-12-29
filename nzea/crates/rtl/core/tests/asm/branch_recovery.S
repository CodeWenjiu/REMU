    .section .text
    .globl _start
_start:
    auipc x2, 0
    addi  x3, x0, 42
    addi  x4, x0, 6
#ifdef __riscv_mul
    div   x6, x3, x4
#else
    addi  x6, x0, 7
#endif
    jalr  x1, 33(x2)
    addi  x9, x8, 1
    j     done
    sw    x9, 264(x0)
outer:
    jal   x5, inner
    addi  x8, x7, 1
    jalr  x0, 0(x1)
    sw    x9, 264(x0)
inner:
    addi  x7, x6, 1
    jalr  x0, 0(x5)
    sw    x9, 264(x0)
done:
    addi  x10, x9, 1
1:  j     1b
