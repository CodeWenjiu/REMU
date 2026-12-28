    .section .text
    .globl _start
_start:
    li    s0, 0x00100000
    li    s1, 0x02004000
    li    s2, 0x0200c000
    li    s3, 0x20000000
    li    s4, 0x20004000
    li    s5, 0x80001000
    lw    s6, 0(s5)
    beqz  s6, external
    li    t0, 1
    bne   s6, t0, setup
    li    s4, 0x20008000
    j     setup
external:
    li    s3, 0x80002000
    li    s4, 0x80004000
setup:
    la    t0, handler
    la    t1, end_image
    mv    t2, s3
copy:
    lw    t3, 0(t0)
    sw    t3, 0(t2)
    addi  t0, t0, 4
    addi  t2, t2, 4
    bne   t0, t1, copy
    li    s7, -1
    li    s8, 0
    li    s9, 8
    li    t0, 73
    sw    t0, 0(s4)
    fence rw, rw
    csrw  mtvec, s3
    li    t0, 128
    csrw  mie, t0
    csrsi mstatus, 8
    addi  t0, s3, 16
    jr    t0
    .balign 16
handler:
    addi  s8, s8, 1
    sw    s7, 4(s1)
    fence iorw, iorw
    mret
arm:
    mv    t1, s8
    lw    t2, -8(s2)
    addi  t2, t2, 38
    add   t2, t2, s8
    sw    t2, 0(s1)
    sw    zero, 4(s1)
wait_event:
    lw    t3, 0(s4)
    addi  t3, t3, 1
    beq   t1, s8, wait_event
    li    t4, 74
    bne   t3, t4, fail
    bne   s8, s9, arm
    li    a0, 1
    sw    a0, 0(s0)
1:  j     1b
fail:
    sw    zero, 0(s0)
2:  j     2b
end_image:
