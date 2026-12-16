use std/assert

def main [--target: string = core, --pending-irq, --integer-irq] {
    let mode = if $integer_irq { 'integer' } else if $pending_irq { 'pending' } else { 'timer' }
    let out = $'target/rv32imf-($target)-($mode)'
    let isa = if $integer_irq { 'rv32im' } else { 'rv32imf' }
    let defines = if $integer_irq { ['-DINTEGER_IRQ' '-DPENDING_IRQ'] } else if $pending_irq { ['-DPENDING_IRQ'] } else { [] }
    let source = $env.FILE_PWD | path join rv32imf.S
    let host = rustc -vV | lines | parse 'host: {triple}' | get 0.triple
    let lld = rustc --print sysroot | path join lib rustlib $host bin rust-lld
    cargo build -p remu_tui
    with-env {NIX_HARDENING_ENABLE: ''} {
        clang --target=riscv32-unknown-elf $'-march=($isa)_zicsr' -mabi=ilp32 ...$defines -c $source -o $'($out).o'
    }
    ^$lld -flavor gnu -m elf32lriscv --omagic -Ttext=0x80000000 -e _start $'($out).o' -o $'($out).elf'
    let node = $'elf=($out).elf,isa=($isa | str replace rv riscv),platform=nzea,difftest=remu,sim-opt=target=($target),sim-opt=watchdog=3x5'
    ^target/debug/remu_tui --node $node --batch --run-report $'($out).json' --max-commits 5000 --startup continue
    let result = open $'($out).json' | get nodes.0
    assert $result.complete
    if not $integer_irq { assert ($result.mmio_syncs > 0) }
    assert ($result.compared_commits > 0)
    assert equal ($result.compared_commits + $result.mmio_syncs) $result.commits
    $result | select reason commits compared_commits mmio_syncs cycles
}
