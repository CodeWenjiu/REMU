#!/usr/bin/env -S nu --no-config-file

const here = path self .

export const root = path self ../../../../..
export const out = ($root | path join build fp32)
const archives = {
    HardFloat-1: '6b3757c9fbfa2230c6a2b84605e39372cb589dd7500e979c4f0b8ecc8a03b14b'
    SoftFloat-3e: '21130ce885d35c1fe73fc1e1bf2244178167e05c6747cad5f450cc991714c746'
}

export def unpack [work: path, ...names: string] {
    mkdir $out
    for name in $names {
        let archive = $out | path join $'($name).zip'
        let cached = $archive | path exists
        let data = if $cached {
            open --raw $archive
        } else {
            http get --raw --max-time 30sec $'https://www.jhauser.us/arithmetic/($name).zip'
        }
        if ($data | hash sha256) != ($archives | get $name) {
            error make {msg: $'Checksum mismatch for ($archive)'}
        }
        if not $cached { $data | save --raw $archive }
        ^unzip -q $archive -d $work
    }
}

export def prepare [work: path] {
    let src = $work | path join HardFloat-1 source
    let modules = [HardFloat_primitives HardFloat_rawFN RISCV/HardFloat_specialize isSigNaNRecFN
        fNToRecFN recFNToFN mulAddRecFN divSqrtRecFN_small compareRecFN recFNToIN iNToRecFN]
    let sources = $modules | each { |name| $src | path join $'($name).v' }
    # Icarus 13 rejects Release 1's duplicate declaration of this ANSI output.
    let divider = $src | path join divSqrtRecFN_small.v
    let text = open --raw $divider
    let declaration = '    wire sqrtOpOut;'
    if ($text | split row $declaration | length) != 2 { error make {msg: 'Unexpected divider source'} }
    $text | str replace $declaration '' | save --force $divider
    let rtl = $work | path join Fp32Probe.sv
    ^iverilog -E -g2012 -I ($src | path join RISCV) -I $src -o $rtl ...$sources
    let vendor = open --raw $rtl
    ['/* verilator lint_off WIDTH */' $vendor '/* verilator lint_on WIDTH */' (open --raw ($here | path join Fp32Probe.sv))]
        | str join (char nl) | save --force $rtl
    $rtl
}

export def main [destination: path] {
    let work = mktemp --directory --tmpdir-path /tmp nzea-hardfloat-XXXXXXXX
    try {
        unpack $work HardFloat-1
        let rtl = prepare $work
        (open --raw $rtl) + (open --raw ($here | path join FpIssue.sv)) | save --force $destination
    } finally { rm --recursive $work }
}
