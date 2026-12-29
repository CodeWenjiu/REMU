use std/assert

def main [--target: string = core, --pending-irq, --integer-irq, --check-replay] {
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
    let node = $'elf=($out).elf,isa=($isa | str replace rv riscv),platform=cosim,difftest=remu,sim-opt=target=($target),sim-opt=watchdog=3x5'
    let run = $'target/replay-(random uuid)'
    let args = if $check_replay { [--artifacts $run --history 5] } else { [] }
    ^target/debug/remu_tui --node $node --batch ...$args --run-report $'($out).json' --max-commits 5000 --startup continue
    let result = open $'($out).json' | get nodes.0
    assert $result.complete
    if not $integer_irq { assert ($result.mmio_syncs > 0) }
    assert ($result.compared_commits > 0)
    assert equal ($result.compared_commits + $result.mmio_syncs) $result.commits
    if $check_replay {
        let manifest = $run | path join manifest.json
        let replay = $'($run)-wave'
        let first = $result.cycles - 20
        assert (open $manifest).replayable
        assert equal (open --raw ($run | path join commits.jsonl) | lines | length) 5
        ^target/debug/remu_tui --node $node --batch --replay $manifest --artifacts $replay --wave-window $'($first)..($result.cycles)' --startup continue
        let saved = open ($replay | path join manifest.json)
        assert $saved.replay_match
        assert equal $saved.nodes.0.wave.first_cycle $first
        assert equal $saved.nodes.0.wave.last_cycle $result.cycles
        let wave = $saved.nodes.0.wave
        assert (($replay | path join $wave.path) | path exists)
        assert equal (open --raw ($replay | path join $wave.trace) | hash sha256) $saved.files.'trace.json'.sha256
        let sample = $wave.samples | first
        let value = ^just pulse-run $replay $sample.0 --scope $'($wave.top).debugger' --signals trace.valid --json | from json
        assert equal $value.samples.0.time (2 * ($sample.1 - $first))
        assert equal $value.samples.0.'trace.valid' 1
        let outside = do { ^just pulse-run $replay 0 } | complete
        assert ($outside.exit_code != 0 and ($outside.stderr | str contains 'Commit 0 was not recorded'))
        let copy = $'($run)-corrupt'
        cp -r $run $copy
        '[]' | save --force ($copy | path join inputs.json)
        let bad = do { ^target/debug/remu_tui --node $node --batch --replay ($copy | path join manifest.json) --startup continue } | complete
        assert ($bad.exit_code != 0)
        assert ($bad.stderr | str contains 'checksum mismatch')
    }
    $result | select reason commits compared_commits mmio_syncs cycles
}
