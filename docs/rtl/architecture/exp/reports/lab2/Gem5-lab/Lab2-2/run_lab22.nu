#!/usr/bin/env nu

def main [--output: path] {
    let gem5 = $env.GEM5? | default '/workspace/gem5-lab/build/X86/gem5.opt'
    let lab = $env.LAB? | default '/workspace/gem5-lab/lab2'
    let out = $output | default { $env | transpose key value | where key == OUT | get value | get -o 0 } | default ($lab | path join results22)
    let inputs = {compute: 500000, seq: 1048576, rand: 524288}
    let cases = {
        w8-1g-nol2: [8 1GHz none]
        w8-4g-nol2: [8 4GHz none]
        w2-1g-nol2: [2 1GHz none]
        w8-1g-l2-256k-8: [8 1GHz '256KiB' 8]
        w8-1g-l2-256k-4: [8 1GHz '256KiB' 4]
        w8-1g-l2-2m-8: [8 1GHz '2MiB' 8]
        w8-1g-l2-16m-8: [8 1GHz '16MiB' 8]
    }
    let benches = $env.BENCHES? | default { $inputs | columns | str join ' ' } | split row -r '\s+'
    let configs = $env.CONFIGS? | default { $cases | columns | str join ' ' } | split row -r '\s+'
    for bench in $benches {
        let input = $inputs | get $bench
        let binary = $lab | path join $'bench_($bench)'
        for config in $configs {
            let case = $cases | get $config
            let assoc = if ($case | length) == 4 { ['--l2-assoc' $case.3] } else { [] }
            let dir = $out | path join $bench $config
            mkdir $dir
            print $'== ($bench) ($config)'
            (^$gem5 -d $dir ($lab | path join lab22.py) --width $case.0 --freq $case.1
                --l2-size $case.2 ...$assoc --binary $binary --args $input)
        }
    }
}
