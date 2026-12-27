    .section .text
    .globl _start
_start:
    li    s0, 0x00100000
    li    s1, 0x00200000
    li    s2, 0x20000000
    li    s3, 0x20008000
    li    t0, 0x80001000
    lw    s4, 0(t0)
    beqz  s4, external
    li    t0, 0x2000c000
    li    t1, 0x12345678
    sw    t1, -4(s3)
    sw    t1, 0(s3)
    sw    t1, -4(t0)
    sb    zero, 1(s3)
    sw    zero, 0(t0)
    fence rw, rw
    lw    t2, -4(s3)
    bne   t2, t1, fail
    lw    t2, -4(t0)
    bne   t2, t1, fail
    lw    t2, 0(t0)
    bnez  t2, fail
    lw    t2, 0(s3)
    li    t1, 0x12340078
    bne   t2, t1, fail
    li    t0, 1
    beq   s4, t0, load_image
    li    s3, 0x20004000
    j     load_image
external:
    li    s2, 0x80002000
    li    s3, 0x80004000
load_image:
    la    t0, step
    la    t1, end_step
    mv    t2, s2
copy:
    lw    t3, 0(t0)
    sw    t3, 0(t2)
    addi  t0, t0, 4
    addi  t2, t2, 4
    bne   t0, t1, copy
    li    t0, 7
    sw    t0, 0(s3)
    fence rw, rw
    li    s5, 9
run:
    sw    zero, 0(s1)
    jalr  ra, 0(s2)
    sw    zero, 4(s1)
    addi  s5, s5, -1
    bnez  s5, run
    lw    t0, 0(s3)
    li    t1, 61
    bne   t0, t1, fail
    lw    t0, 8(s1)
    li    t1, 8
    bne   t0, t1, fail
    li    a0, 1
    sw    a0, 0(s0)
1:  j     1b
fail:
    sw    zero, 0(s0)
2:  j     2b
    .balign 16
step:
    .rept 3
    lw    a0, 0(s3)
    addi  a0, a0, 2
    sw    a0, 0(s3)
    .endr
    fence rw, rw
    ret
end_step:
