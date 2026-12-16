.text
.globl _start
_start:
#ifndef INTEGER_IRQ
    la t0, handler
    csrw mtvec, t0
    li s1, 0
    fmv.w.x f0, zero
    beqz s1, fail
    li t0, 0x2000
    csrs mstatus, t0
    li s0, 0x80001000
    li t0, 0x3fc00000
    sw t0, 0(s0)
    flw f0, 0(s0)
    fadd.s f1, f0, f0
    fsw f1, 4(s0)
    lw t1, 4(s0)
    li t0, 0x40400000
    bne t0, t1, fail
    fsrmi 1
    fcvt.w.s t0, f0, dyn
    li t1, 1
    bne t0, t1, fail
    fcvt.s.w f2, t0
    fsrmi 3
    fcvt.wu.s t0, f0, dyn
    li t1, 2
    bne t0, t1, fail
    fcvt.s.wu f3, t0
    fsub.s f4, f0, f0
    fdiv.s f5, f0, f4
    frflags t0
    li t1, 9
    bne t0, t1, fail
    fsflagsi 0
    frflags t0
    bnez t0, fail
    fmul.s f6, f0, f0
    fsqrt.s f7, f6
    fmadd.s f8, f0, f2, f0
    fmsub.s f9, f0, f2, f0
    fnmsub.s f10, f0, f2, f0
    fnmadd.s f11, f0, f2, f0
    feq.s t0, f7, f0
    beqz t0, fail
    flt.s t0, f2, f3
    fle.s t1, f2, f2
    fneg.s f12, f4
    fmin.s f13, f4, f12
    fmax.s f14, f4, f12
    fclass.s t0, f13
    li t1, 8
    bne t0, t1, fail
    li t0, 0x7f800123
    fmv.w.x f0, t0
    beq t0, t0, taken
    fmv.w.x f0, zero
taken:
    fmv.x.w t1, f0
    bne t0, t1, fail
    fadd.s f2, f0, f0
    fmv.x.w t1, f2
    li t0, 0x7fc00000
    bne t0, t1, fail
    frflags t1
    li t0, 16
    bne t0, t1, fail
#endif
    la t0, timer
    csrw mtvec, t0
    li s2, 0x02004000
    li s3, 0
#ifdef PENDING_IRQ
    sw zero, 0(s2)
    sw zero, 4(s2)
#else
    li t0, -1
    sw t0, 4(s2)
#endif
    li t0, 128
    csrs mie, t0
    csrsi mstatus, 8
#ifndef PENDING_IRQ
    li t0, 140
    sw t0, 0(s2)
    sw zero, 4(s2)
wait_timer:
    fadd.s f3, f1, f1
    beqz s3, wait_timer
#endif
#ifdef INTEGER_IRQ
    addi s4, s4, 1
#else
    fadd.s f3, f1, f1
#endif
    beqz s3, fail
    li t1, 0x5555
    j finish
timer:
    csrw mie, zero
    csrr t0, mcause
    li t1, 0x80000007
    bne t0, t1, fail
    li t0, -1
    sw t0, 4(s2)
    li s3, 1
    mret
handler:
    csrr t0, mcause
    li t1, 2
    bne t0, t1, fail
    li s1, 1
    csrr t0, mepc
    addi t0, t0, 4
    csrw mepc, t0
    mret
fail:
    li t1, 0x3333
finish:
    li t0, 0x100000
    sw t1, 0(t0)
    j .
