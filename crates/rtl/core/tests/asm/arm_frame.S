// The arm is connected to the tile's I2C master. Difftest checks register values.
// Use the waveform to measure the interval from a request to its response.
//
// just asm-elf arm_frame riscv32im
// just run ...[
//   --node 'elf=build/asm/arm_frame-riscv32im.elf,isa=riscv32im,platform=cosim,difftest=remu,sim-opt=target=tile,sim-opt=watchdog=3x30,dev-addon=configs/devices/arm.conf'
//   --batch --startup '{' func trace wave-form on '}' and '{' continue '}'
// ]
//
// Exit: the SiFive test finisher (0x0010_0000) gets 0x5555, or (code << 16) | 0x3333 when a check fails.

    .section .text
    .globl _start
_start:
    li      t0, 0x8A000000          // the arm block's register file
    lw      t1, 0x00(t0)            // NU — one frame
    beqz    t1, fail_1

    lw      t5, 0x30(t0)            // QPOS[0] — one frame; the value is the model's, only the access is on trial

    li      t2, 0x3F000000          // 0.5f
    sw      t2, 0x08(t0)            // TARGET[0] = 0.5 — one frame
    lw      t3, 0x08(t0)            // read it back — one frame
    bne     t3, t2, fail_2

    lw      t6, 0x04(t0)            // NQ — one frame
    beqz    t6, fail_3

pass:
    li      t0, 0x00100000
    li      t1, 0x5555
    sw      t1, 0(t0)
    j       pass

fail_1:
    li      a0, 1
    j       fail
fail_2:
    li      a0, 2
    j       fail
fail_3:
    li      a0, 3
    j       fail

fail:
    slli    a0, a0, 16
    li      t1, 0x3333
    or      a0, a0, t1
    li      t0, 0x00100000
    sw      a0, 0(t0)
    j       fail