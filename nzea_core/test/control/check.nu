#!/usr/bin/env nu

use build.nu
use run-core.nu
use compare.nu

def main [] {
    build
    mut runs = []
    if ($env.A0_RTL? | is-not-empty) {
        run-core $env.A0_RTL a0 rv32im
        $runs ++= [a0]
    }
    let profiles = [[name isa bpu];
        [im rv32im 'bimodal:64:4']
        [f rv32imf 'bimodal:64:4']
        [btb rv32im 'bimodal:64:16']
        [ras rv32im 'bimodal:64:16+ras:8']
        [pht rv32im 'bimodal:128:16+ras:8']
    ]
    let count = if $env.CONTROL_RAS? == '1' { 5 } else { 2 }
    for profile in ($profiles | first $count) {
        let rtl = $'build/control/rtl-($profile.name)'
        let target = $profile.isa | str replace 'rv' 'riscv'
        ^timeout 45s just dump --target core --flow yosys --isa $target --bpu $profile.bpu --outDir $rtl
        run-core $rtl $profile.name $profile.isa
        $runs ++= [$profile.name]
    }
    compare $runs.0 ...($runs | skip)
}
