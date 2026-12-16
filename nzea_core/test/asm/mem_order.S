    .section .text
    .globl _start
_start:
    la   t0, handler
    csrw mtvec, t0
    li   t0, 128
    csrw mie, t0
    csrsi mstatus, 8
    .rept 64
    sw   zero, 512(zero)
    .endr
    lw   t1, 256(zero)
    sw   t0, 272(zero)
    fence iorw, iorw
    addi t2, t1, 1
1:  j    1b
handler:
    mret
    sw   zero, 264(zero)
