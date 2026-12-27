    .section .text
    .globl _start
_start:
    # Vectored mtvec: BASE + 4 * MTIP = handler, MODE = 1.
    la    t0, handler - 27
    csrw  mtvec, t0
    li    t0, 128
    csrw  mie, t0
    csrsi mstatus, 8
    jal   x5, 2f
2:  addi  x7, x0, 2
    addi  x8, x0, 3
    jal   x1, target
    sw    x0, 264(x0)
handler:
    mret
    sw    x0, 264(x0)
target:
    addi  x9, x1, 1
1:  j     1b
