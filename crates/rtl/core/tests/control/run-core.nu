#!/usr/bin/env -S nu --no-config-file

const src = path self .

def checks [rtl: path, isa: string] {
    let flags = if $isa == 'rv32imc' { ['-DCOMPRESSED'] } else { [] }
    let config = open ($rtl | path join resolved-config.json)
    let bpu = $config.effective.bpu | default ''
    if $bpu !~ '^(gshare|tage):' { return $flags }
    let staged = $bpu | str contains '+lookup:staged'
    let registered = ($staged or ($bpu | str contains '+predecode:')) and not ($bpu | str contains '+restart:early')
    [
        ...$flags
        '-DCHECK_HISTORY'
        (if ($bpu | str contains '+history:spec') { '-DCHECK_SPEC' })
        (if $staged { '-DCHECK_STAGED' })
        (if $registered { '-DCHECK_REGISTERED' })
    ] | compact
}

export def main [rtl: path, name: string, isa: string, --out: path = 'build/control'] {
    let dir = $out | path join $name | path expand
    mkdir $dir
    cp ($out | path join $isa step.hex) $dir
    let flags = if $name == 'a0' { ['-DBASELINE'] } else { checks $rtl $isa }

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
    $isa | save --force isa
}
