#!/usr/bin/env -S nu --no-config-file

use std/assert
const root = path self ../../../..

def fixture [wave: path] {
    '$timescale 1 ns $end
$scope module tb $end
$var wire 1 ! clock $end
$var wire 1 a req $end
$var wire 1 b rsp $end
$var wire 4 c req_tag $end
$var wire 4 d rsp_tag $end
$upscope $end
$enddefinitions $end
' | save $wave
    let tags = 0..15 | each { |i|
        $i | format number | get binary | str substring 2.. | fill -a right -c '0' -w 4
    }
    0..<16384 | each { |i|
        let req = ($i mod 4 == 0) | into int
        let rsp = ($i >= 7 and $i mod 4 == 3) | into int
        let a = $tags | get (($i // 4) mod 16)
        let b = $tags | get ((($i + 64 - 7) // 4) mod 16)
        $'#(2 * $i)
0!
($req)a
($rsp)b
b($a) c
b($b) d
#(2 * $i + 1)
1!
'
    } | str join | save --append $wave
}

def batch [wave: path, pulse: path] {
    job spawn {
        try {
            generate { |i = 0|
                let command = job recv --timeout 10sec
                if $command != '' { {out: ($command + (char nl)), next: ($i + 1)} }
            } | to text --no-newline | ^$pulse --wave $wave --json batch - err> /dev/null
                | lines | each { |line| $line | job send 0 } | ignore
            'done' | job send 0
        } catch { |err| $err.msg | job send 0 }
    }
}

def measure [wave: path, pulse: path] {
    let tx = 'property --event "tx = pair(req,rsp,req_tag,rsp_tag)" tb T '
    let single = $tx + '--eval "mean(duration(T.tx))"'
    let triple = $single + ' --eval "max(duration(T.tx))" --eval "histogram(duration(T.tx))"'
    let prefix = 'scan(filter(sample(req,req_tag + 1),item() > 0),0,state() + item())'
    let shared = 'eval --eval "sum(X)" --eval "max(X)" --eval "count(filter(X,item() > 0))"' | str replace --all X $prefix
    let tests = [[name command expected];
        [clock 'property --eval 0 --count' 0]
        ['128 cycles' 'property --cycles 0-128 --eval req --count' 32]
        ['all cycles' 'property --eval req --count' 4096]
        [mean $single [7]]
        ['mean, max, histogram' $triple [7 7 {'7': 4095}]]
        ['shared scan' $shared [71233536 34816 4096]]
        ['1024-cycle lookahead' 'property --eval "1 --1024 0" --count' 0]
    ]
    profile $wave $pulse $tests
    let start = date now
    let id = batch $wave $pulse
    try {
        'info' | job send $id
        let info = job recv --timeout 5sec
        let opened = (date now) - $start
        $info | from json | ignore
        print $'Open through info ($opened)'
        print 'Query                      First (ms)    Hot median (ms)'
        for test in $tests {
            let times = 1..8 | each {||
                let reply = timeit --output {
                    $test.command | job send $id
                    job recv --timeout 5sec
                }
                let result = $reply.output | from json
                let actual = $result.count? | default { $result.results | get value }
                assert equal $actual $test.expected $test.name
                $reply.time / 1ms
            }
            let first = $times.0 | math round -p 3 | fill -a right -w 12
            let hot = $times | skip | math median | math round -p 3 | fill -a right -w 17
            print $'($test.name | fill -w 25)($first)($hot)'
        }
        '' | job send $id
        assert equal (job recv --timeout 2sec) 'done'
    } finally { try { job kill $id } }
}

def profile [wave: path, pulse: path, tests: table] {
    let reset = 'eval --cycles 0-1 --eval 1 --count'
    let input = $tests | each {|t|
        let cold = 1..11 | each { [$reset $t.command] } | flatten
        $cold | append (1..11 | each { $t.command })
    } | flatten | str join (char nl)
    let run = with-env {PULSE_PROFILE: '1'} { do { $input | ^$pulse --wave $wave --json batch - } | complete }
    assert equal $run.exit_code 0 $run.stderr
    let results = $run.stdout | lines
    let times = $run.stderr | lines | where {str starts-with 'pulse.profile '} | each {str substring 14.. | from json}
    assert equal ($times | length) (33 * ($tests | length))
    assert equal ($results | length) ($times | length)
    print 'Median microseconds, fresh plan and window followed by warm stages'
    $tests | enumerate | each {|entry|
        let offset = $entry.index * 33
        let t = $entry.item
        for i in 0..<33 {
            let result = $results | get ($offset + $i) | from json
            if $i < 22 and ($i mod 2 == 0) { assert equal $result.count 1; continue }
            assert equal ($result.count? | default { $result.results | get value }) $t.expected $t.name
        }
        let cold = $times | skip $offset | take 22 | every 2 --skip
        let warm = $times | skip ($offset + 22) | take 11
        let values = $warm | columns | each {|key| { $key: (($warm | get $key | math median) / 1000 | math round -p 2) }} | into record
        let detail = if 'parse' in ($cold | columns) {
            {parse: ($cold.parse | math median | $in / 1000 | math round -p 2), expand: ($cold.expand | math median | $in / 1000 | math round -p 2)}
        } else { {} }
        {query: $t.name, fresh_compile: ($cold.compile | math median | $in / 1000 | math round -p 2), fresh_execute: ($cold.execute | math median | $in / 1000 | math round -p 2)} | merge $detail | merge $values
    } | table -e -w 160 | print
}

def main [--binary: path] {
    let work = mktemp --directory
    try {
        let wave = $work | path join queries.vcd
        fixture $wave
        measure $wave ($binary | default ($root | path join target pulse-release pulse_cli))
    } finally { rm --recursive $work }
}
