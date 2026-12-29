#!/usr/bin/env nu

use ../../core/tests/asm/build-elf.nu disassemble

use program.nu *
const here = path self .

def check-program [name: string, out: path, cached: int] {
    let elf = program $name riscv32i $out
    cd $out
    disassemble $elf $'($name).dis'
    let words = hex $name 4

    let flags = if $name == 'tcm_step' { [$'-P($name).CACHED=($cached)'] } else { [] }
    ^iverilog -g2012 -s $name $'-P($name).WORDS=($words)' ...$flags -o $'($name).vvp' -f filelist.f ($here | path join $'($name).sv')
    for mode in 0..2 {
        run-test $name $'($name)-($mode).log' 8 ('^(TCM|IRQ) PASS mode=' + ($mode | into string) + ' ') $'+mode=($mode)'
    }
}

def main [--rust] {
    for profile in [check direct] {
        let out = if $rust { $'build/rust/tcm/($profile)' } else { $'build/tcm/($profile)' }
        let cached = $profile == 'check'
        let flags = if $cached { [] } else { ['--icache' none '--dcache' none] }

        mkdir $out
        ^timeout 75s just dump --keep-ports --target tile --isa riscv32i --flow yosys --tcm true ...$flags --outDir $out
        if not $cached {
            do {
                cd $out
                ^iverilog -g2012 -s local_ram_tb -o local_ram.vvp -f filelist.f ($here | path join local_ram_tb.sv)
                run-test local_ram local_ram.log 4 '^LocalRam PASS'
                ^iverilog -g2012 -s fetch_order_tb -o fetch_order.vvp -f filelist.f ($here | path join fetch_order_tb.sv)
                run-test fetch_order fetch_order.log 4 '^FetchOrder PASS'
            }
        }
        for name in [tcm_step tcm_irq] { check-program $name $out ($cached | into int) }
    }
}
