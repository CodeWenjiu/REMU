    .section .text
    .globl _start
_start:
    .rept 33
    sw    zero, 512(zero)
    .endr
    fence iorw, iorw
    lw    x6, 256(zero)
    fence rw, rw
    lw    x7, 264(zero)
1:  j     1b
