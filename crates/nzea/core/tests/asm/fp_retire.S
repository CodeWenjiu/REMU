    .macro check rd, data, csr=0, dirty=1, write=1, compare=1
    .pushsection .expected,"a"
    .word \data, (\compare << 15) | (\write << 14) | (\dirty << 13) | (\rd << 8) | \csr
    .popsection
    .endm
    .section .text
    .globl _start
_start:
    li s0, 0x00100000
    li s1, 0x20008000
    li s2, 0
    li s3, 0
    la t0, handler
    ori t0, t0, 1
    csrw mtvec, t0
    li t1, 43
    sw t1, 0(s1)
    fsw f0, 0(s1)
    frcsr t2
    lw t0, 0(s1)
    bne t0, t1, fail
    li t0, 0x2000
    csrs mstatus, t0
    li t0, 0x3f800000
    fmv.w.x f0, t0
    check 0, 0x3f800000
    csrr t0, mstatus
    li t1, 0x80006000
    and t0, t0, t1
    bne t0, t1, fail
    li t0, 2
    fcvt.s.w f1, t0
    check 1, 0x40000000
    fcvt.s.wu f2, t0
    check 2, 0x40000000
    fmadd.s f3, f1, f2, f0
    check 3, 0x40a00000
    fmsub.s f4, f1, f2, f0
    check 4, 0x40400000
    fnmsub.s f5, f1, f2, f0
    check 5, 0xc0400000
    fnmadd.s f6, f1, f2, f0
    check 6, 0xc0a00000
    fadd.s f7, f4, f0
    check 7, 0x40800000
    fsub.s f8, f7, f1
    check 8, 0x40000000
    fmul.s f9, f8, f8
    check 9, 0x40800000
    fsqrt.s f10, f9
    check 10, 0x40000000
    fdiv.s f11, f4, f10
    check 11, 0x3fc00000
    fsw f11, 4(s1)
    check 0, 0, 0, 0, 0, 0
    flw f31, 4(s1)
    check 31, 0x3fc00000
    fmv.x.w a0, f31
    check 0, 0x3fc00000, 0, 0, 0
    li t0, 0x3fc00000
    bne t0, a0, fail
    feq.s a0, f31, f11
    check 0, 1, 0, 0, 0
    flt.s a0, f31, f1
    check 0, 1, 0, 0, 0
    fle.s a0, f1, f31
    check 0, 0, 0, 0, 0
    fsgnj.s f12, f1, f5
    check 12, 0xc0000000
    fsgnjn.s f13, f1, f5
    check 13, 0x40000000
    fsgnjx.s f14, f12, f5
    check 14, 0x40000000
    fmv.w.x f15, zero
    check 15, 0
    fneg.s f16, f15
    check 16, 0x80000000
    fmin.s f17, f15, f16
    check 17, 0x80000000
    fmax.s f18, f15, f16
    check 18, 0
    fclass.s a0, f17
    check 0, 8, 0, 0, 0
    beq zero, zero, skip
    fdiv.s f0, f1, f15
skip:
    fsrmi a0, 1
    check 0, 0, 0x20, 1, 0
    fcvt.w.s a0, f11, dyn
    check 0, 1, 0x21, 1, 0
    fcvt.wu.s a0, f11, rup
    check 0, 2, 0x21, 1, 0
    fdiv.s f19, f1, f15
    check 19, 0x7f800000, 0x29
    fsqrt.s f20, f12
    check 20, 0x7fc00000, 0x39
    frflags a0
    check 0, 25, 0x39, 0, 0
    csrci fflags, 8
    check 0, 25, 0x31, 1, 0
    csrsi fflags, 2
    check 0, 17, 0x33, 1, 0
    fsrmi a0, 5
    check 0, 1, 0xb3, 1, 0
    fadd.s f1, f2, f3, dyn
    .word 0x003150d3
    fscsr a0, zero
    check 0, 0xb3, 0, 1, 0
    li t0, 1
    fmv.w.x f21, t0
    check 21, 1
    fadd.s f22, f21, f21
    check 22, 2
    li t0, 0x7f800001
    fmv.w.x f23, t0
    check 23, 0x7f800001
    fmin.s f24, f23, f0
    check 24, 0x3f800000, 16
    li t0, 0x6000
    csrc mstatus, t0
    csrr t1, mstatus
    bltz t1, fail
    csrs mstatus, t0
    csrr t1, mstatus
    bgez t1, fail
    li t0, 4
    bne s2, t0, fail
    la t0, interrupt
    csrw mtvec, t0
    li t0, 0x02004000
    sw zero, 0(t0)
    sw zero, 4(t0)
    fence
    li t0, 128
    csrw mie, t0
    li t0, 0x2008
    csrw mstatus, t0
divide:
    fdiv.s f25, f1, f15
    check 25, 0x7f800000, 24
resume:
    # A pending MTIP can preempt the divide; only a coincident IRQ reads f25 in the handler.
    bnez s3, flags
    fmv.x.w a0, f25
    check 0, 0x7f800000, 24, 0, 0
flags:
    frflags t0
    check 0, 24, 24, 0, 0
    li t1, 24
    bne t0, t1, fail
    li a0, 1
    sw a0, 0(s0)
1:  j 1b
handler:
    csrr t3, mcause
    li t4, 2
    bne t3, t4, fail
    csrr t3, mepc
    addi t3, t3, 4
    csrw mepc, t3
    addi s2, s2, 1
    mret
interrupt:
    csrw mie, zero
    csrr t0, mepc
    la t1, divide
    beq t0, t1, return_irq
    la t1, resume
    bne t0, t1, fail
    fmv.x.w a0, f25
    li s3, 1
return_irq:
    mret
fail:
    sw zero, 0(s0)
2:  j 2b
