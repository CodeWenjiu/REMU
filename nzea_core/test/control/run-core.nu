#!/usr/bin/env nu

const src = path self .

export def main [rtl: path, name: string, isa: string] {
    let dir = 'build/control' | path join $name | path expand
    mkdir $dir
    cp ('build/control' | path join $isa step.hex) $dir
    let flags = if $name == 'a0' { ['-DBASELINE'] } else { [] }
    let log = $dir | path join compile.log
    cd $rtl
    try {
        (^timeout 45s verilator --binary -j 4 --timing -Wno-PINMISSING --top-module control
            --Mdir ($dir | path join obj) ...$flags -f filelist.f ($src | path join control.sv) out+err> $log)
    } catch { |err|
        open --raw $log | lines | last 24 | str join (char nl) | print --stderr
        error make $err.raw
    }
    cd $dir
    ^timeout 5s obj/Vcontrol | ^tee run.log
    if not (open --raw run.log | lines | any { |line| $line starts-with 'done ' }) {
        error make {msg: $'Incomplete control run ($name)'}
    }
    ^diff -u ../expected.txt outputs.txt
}
