#!/usr/bin/env -S nu --no-config-file

use std/assert

def indirect [rd: int, rs: int] {
    let push = $rd in [1 5]
    if $rs in [1 5] and $rd != $rs {
        if $push { 'coroutine' } else { 'return' }
    } else if $push { 'call' } else { 'jalr' }
}

def branch [inst: int] {
    let quadrant = $inst bit-and 3
    if $quadrant != 3 {
        let op = $inst bit-shr 13
        if $quadrant == 1 {
            if $op in [6 7] { return 'conditional' }
            if $op == 1 { return 'call' }
            if $op == 5 { return 'jal' }
        }
        let rs = ($inst bit-shr 7) bit-and 31
        if $quadrant == 2 and $op == 4 and ($inst bit-and 0x7c) == 0 and $rs != 0 {
            return (indirect (($inst bit-shr 12) bit-and 1) $rs)
        }
        error make {msg: $'Redirect at non-branch ($inst)'}
    }
    let opcode = $inst bit-and 127
    if $opcode == 0x63 { return 'conditional' }
    if $opcode not-in [0x67 0x6f] { error make {msg: $'Redirect at non-branch ($inst)'} }
    let rd = ($inst bit-shr 7) bit-and 31
    if $opcode == 0x67 { return (indirect $rd (($inst bit-shr 15) bit-and 31)) }
    if $rd in [1 5] { 'call' } else { 'jal' }
}

def stats [cycles: list<int>] {
    let bins = $cycles | group-by { |v| $v | math log 2 | math floor | into string }
    {
        count: ($cycles | length), minimum: ($cycles | math min), maximum: ($cycles | math max)
        total: ($cycles | math sum), histogram: ($bins | update cells { length }), cycles: $cycles
    }
}

def analyze [out: path, name: string, expected: binary] {
    cd ($out | path join $name)
    let isa = if ('isa' | path exists) { open --raw isa | str trim } else if $name == 'f' { 'rv32imf' } else { 'rv32im' }
    let log = open --raw run.log | lines
    let steps = $log | where { |s| $s starts-with 'step ' } | each { split words | skip | into int }
    assert equal ($steps | each { |step| $step.0 }) [0 1 2 3 4 5 6 7] $'Incomplete run ($name)'
    assert equal (open --raw outputs.txt | into binary) $expected $'Numeric mismatch in ($name)'
    let trace = open --raw commit.txt
    let retired = $log | parse -r '^done .*commits=(?<count>\d+)' | get 0.count | into int
    assert equal ($trace | lines | length) $retired $'Incomplete retirement trace in ($name)'
    let execute = open --raw execute.txt | lines | collect
    let size = $execute | length
    mut index = 0
    mut pc = '80000000'
    mut previous: any = null
    mut redirects = {}
    mut counts = {}
    mut compressed = 0
    mut cross_word = 0
    for row in ($trace | lines) {
        mut issued = []
        loop {
            if $index >= $size { error make {msg: $'Missing execute for ($pc) in ($name)'} }
            $issued = $execute | get $index | split row -r '\s+'
            $index += 1
            if $issued.1 == $pc { break }
        }
        let inst = $'0x($issued.3)' | into int
        let short = ($inst bit-and 3) != 3
        if $short {
            if $isa != 'rv32imc' { error make {msg: $'Compressed encoding at ($pc)'} }
            $compressed += 1
        } else if $isa == 'rv32imc' and (($'0x($pc)' | into int) bit-and 2) != 0 {
            $cross_word += 1
        }
        if $previous != null {
            let kind = $previous.kind
            let old = $redirects | get -o $kind | default {misses: 0, lost: 0}
            let loss = ($issued.0 | into int) - $previous.cycle - 1
            $redirects = $redirects | upsert $kind {misses: ($old.misses + 1), lost: ($old.lost + $loss)}
        }
        $previous = if $issued.2 != '0' { {kind: (branch $inst), cycle: ($issued.0 | into int)} }
        let opcode = $inst bit-and 127
        let kind = if $opcode in [7 39 67 71 75 79 83] { 'F' } else if $opcode == 51 and ($inst bit-shr 25) == 1 { 'M' } else { 'other' }
        $counts = $counts | upsert $kind (($counts | get -o $kind | default 0) + 1)
        $pc = $row | str substring 0..<8
    }
    assert equal ('F' in $counts) ($isa == 'rv32imf') $'Unexpected ISA mix in ($name)'
    if $isa == 'rv32imc' {
        assert ($compressed > 0 and $cross_word > 0) $'Missing compressed or cross-word instructions in ($name)'
    }
    let cycles = $steps | each { last }
    {
        isa: $isa, sha256: ($trace | hash sha256), instructions: $counts, redirects: $redirects
        compressed: $compressed, cross_word: $cross_word
        foc: (stats ($cycles | skip | first 3)), contact: (stats ($cycles | skip 5))
    }
}

export def main [first: string, --out: path = 'build/control', ...others: string] {
    let expected = open --raw ($out | path join expected.txt)
    assert equal ($expected | lines | length) 56
    let runs = [$first ...$others] | each { |name| {($name): (analyze $out $name ($expected | into binary))} } | into record
    for group in ($runs | values | group-by isa | values) {
        assert equal ($group | get sha256 | uniq | length) 1 $'Retirement mismatch for ($group.0.isa)'
    }
    $runs | items { |name, r| print $'($name) ($r.instructions | to nuon) ($r.foc.total) ($r.contact.total) ($r.redirects | to nuon)' } | ignore
    $runs | to json --indent 2 | save --force ($out | path join summary.json)
}
