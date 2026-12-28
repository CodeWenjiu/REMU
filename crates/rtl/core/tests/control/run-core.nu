#!/usr/bin/env nu

const src = path self .

export def main [rtl: path, name: string, isa: string, --out: path = 'build/control'] {
    let dir = $out | path join $name | path expand
    mkdir $dir
    cp ($out | path join $isa step.hex) $dir
    let flags = match $name {
        'a0' => ['-DBASELINE']
        'gshare' | 'wideg' | 'tage' | 'direct' | 'inline8' | 'pipe' => ['-DCHECK_HISTORY']
        'spec' | 'full' | 'both' | 'gspec' => ['-DCHECK_HISTORY' '-DCHECK_SPEC']
        'wfour' => ['-DCHECK_HISTORY' '-DCHECK_STAGED' '-DHISTORY_WIDTH=32' '-DCHECK_EARLY']
        'vxor' | 'vshort' | 'earlytage' | 'ahead' | 'cpage' | 'apage' => ['-DCHECK_HISTORY' '-DCHECK_SPEC' '-DCHECK_STAGED' '-DHISTORY_WIDTH=32' '-DCHECK_EARLY']
        'v16' | 'v32' | 'vboth' | 'early8' => ['-DCHECK_HISTORY' '-DCHECK_STAGED' '-DHISTORY_WIDTH=8' '-DCHECK_EARLY']
        'filltage' | 'staged' | 'stage8' => ['-DCHECK_HISTORY' '-DCHECK_SPEC' '-DCHECK_STAGED' '-DHISTORY_WIDTH=32']
        'fast8' => ['-DCHECK_HISTORY' '-DCHECK_STAGED' '-DHISTORY_WIDTH=4']
        'base16t' | 'pair32t' | 'midtage' | 'compact' | 'compact2' => ['-DCHECK_HISTORY' '-DCHECK_STAGED' '-DHISTORY_WIDTH=8']
        _ => []
    }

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
