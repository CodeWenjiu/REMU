#!/usr/bin/env -S nu --no-config-file

use program.nu *
const here = path self .

def main [out: path = 'build/tcm/fp', --irq-at-fdiv] {
    let elf = program fp_retire riscv32imf $out
    cd $out
    ^llvm-objcopy -O binary --only-section=.expected $elf expected.bin
    let words = hex fp_retire 4
    let events = hex expected 8
    (^iverilog -g2012 -gstrict-expr-width -s fp_retire $'-Pfp_retire.WORDS=($words)'
        $'-Pfp_retire.EVENTS=($events)' -o fp_retire.vvp -f filelist.f ($here | path join fp_retire.sv))
    let args = if $irq_at_fdiv { ['+irq_at_fdiv'] } else { [] }
    let log = if $irq_at_fdiv { 'fp_retire-fdiv.log' } else { 'fp_retire.log' }
    run-test fp_retire $log 8 '^FP PASS ' ...$args
}
