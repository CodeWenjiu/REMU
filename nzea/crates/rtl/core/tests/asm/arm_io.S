    .section .text
    .globl _start
_start:
    li s0, 0x00100000
    li s1, 0x8c000000
    li s2, 0x8b000020
    li s3, 0x8a000000
    li s4, 0x02004000
    li s5, 0x0200c000
    li s6, -1
    li s7, 0
    sw s6, 4(s4)
    fence iorw, iorw
    la t0, handler
    csrw mtvec, t0
    li t0, 128
    csrw mie, t0
    csrsi mstatus, 8
    lw t0, -8(s5)
    addi t0, t0, 100
    sw t0, 0(s4)
    sw zero, 4(s4)
    fence iorw, iorw
    lw a0, 0(s1)
    lw a1, 4(s1)
    beqz a1, scan
    addi a2, s1, 16
points:
    lw t0, 0(a2)
    lw t1, 4(a2)
    lw t2, 8(a2)
    addi a2, a2, 12
    addi a1, a1, -1
    bnez a1, points
    sw a0, 12(s1)
    li t0, 2
    sw t0, 8(s1)
scan:
    li a1, 64
    li a2, 0x20008000
read_ray:
    lw a0, 0(s2)
    sw a0, 0(a2)
    addi s2, s2, 4
    addi a2, a2, 4
    addi a1, a1, -1
    bnez a1, read_ray
    fence iorw, iorw
    li a2, 0x20008000
    li a1, 8
    addi a3, s3, 8
publish:
    lw a0, 0(a2)
    sw a0, 0(a3)
    addi a2, a2, 32
    addi a3, a3, 4
    addi a1, a1, -1
    bnez a1, publish
    li t0, 1
    sw t0, 40(s3)
    fence iorw, iorw
    sw s7, 0(s0)
1:  j 1b
handler:
    addi s7, s7, 1
    sw s6, 4(s4)
    fence iorw, iorw
    mret
