#!/usr/bin/env nu

use std/assert

def branch [inst: int] {
    let opcode = $inst bit-and 127
    if $opcode == 0x63 { return 'conditional' }
    if $opcode not-in [0x67 0x6f] { error make {msg: $'Redirect at non-branch ($inst)'} }
    let rd = ($inst bit-shr 7) bit-and 31
    let rs = ($inst bit-shr 15) bit-and 31
    let push = $rd in [1 5]
    if $opcode == 0x67 and $rs in [1 5] and $rd != $rs {
        if $push { 'coroutine' } else { 'return' }
    } else if $push { 'call' } else if $opcode == 0x67 { 'jalr' } else { 'jal' }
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
    let steps = open --raw run.log | lines | where { |s| $s starts-with 'step ' } | each { split words | skip | into int }
    assert equal ($steps | each { |step| $step.0 }) [0 1 2 3 4 5 6 7] $'Incomplete run ($name)'
    assert equal (open --raw outputs.txt | into binary) $expected $'Numeric mismatch in ($name)'
    let trace = open --raw commit.txt
    let execute = open --raw execute.txt | lines | collect
    let size = $execute | length
    mut index = 0
    mut pc = '80000000'
    mut previous: any = null
    mut redirects = {}
    mut counts = {}
    for row in ($trace | lines) {
        mut issued = []
        loop {
            if $index >= $size { error make {msg: $'Missing execute for ($pc) in ($name)'} }
            $issued = $execute | get $index | split row -r '\s+'
            $index += 1
            if $issued.1 == $pc { break }
        }
        let inst = $'0x($issued.3)' | into int
        if ($inst bit-and 3) != 3 { error make {msg: $'Compressed encoding at ($pc)'} }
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
    assert equal ('F' in $counts) ($name == 'f') $'Unexpected ISA mix in ($name)'
    let cycles = $steps | each { last }
    {
        sha256: ($trace | hash sha256), instructions: $counts, redirects: $redirects
        foc: (stats ($cycles | skip | first 3)), contact: (stats ($cycles | skip 5))
    }
}

export def main [first: string, --out: path = 'build/control', ...others: string] {
    let expected = open --raw ($out | path join expected.txt)
    assert equal ($expected | lines | length) 56
    let runs = [$first ...$others] | each { |name| {($name): (analyze $out $name ($expected | into binary))} } | into record
    let hashes = $runs | transpose name run | where name != f | get run.sha256 | uniq
    assert (($hashes | length) <= 1) 'Retirement mismatch'
    $runs | items { |name, r| print $'($name) ($r.instructions | to nuon) ($r.foc.total) ($r.contact.total) ($r.redirects | to nuon)' } | ignore
    $runs | to json --indent 2 | save --force ($out | path join summary.json)
}
