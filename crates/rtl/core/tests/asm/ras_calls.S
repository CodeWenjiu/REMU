    .section .text
    .globl _start
_start:
    li    x8, 4
loop:
    jal   x1, outer
    jal   x1, outer
    addi  x8, x8, -1
    bnez  x8, loop
    li    x9, 1
1:  j     1b
outer:
    jal   x5, inner
    .rept 6
    nop
    .endr
    jalr  x0, 0(x1)
inner:
    .rept 6
    nop
    .endr
    jalr  x0, 0(x5)
