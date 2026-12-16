#!/usr/bin/env nu

const here = path self .

use std/assert

def main [rtl: path] {
    let dir = $rtl | path expand
    const root = path self ../../..
    let events = $root | path join nzea_core src middle isu issue.pulse
    let expected = {
        'Issue.backpressure': [9 10 11 12]
        'Issue.operand_wait': [13 14]
        'Issue.fp_wait': [15]
        'Issue.uop_move': [16]
    }
    let original = $env.PWD
    let work = mktemp --directory
    try {
        cd $work
        let modules = [Isu.sv OperandRead.sv FpIssue.sv] | each { |file| $dir | path join $file }
        let counters = glob ($dir | path join 'stat_core_middle_*wait.sv')
        ^timeout 10s iverilog -g2012 -s tb -o tb ($here | path join issue_tb.sv) ...$modules ...$counters
        ^timeout 3s vvp tb
        let queries = $expected | columns | each { |name| ['--eval' $name] } | flatten
        let pulse = $root | path join target release pulse_cli
        let output = (^timeout 5s $pulse --json --wave issue.vcd property --scope tb.dut
            --event $events tb.dut Issue ...$queries | from json)
        let actual = $output.columns | each { |col| {($col.name): ($col.matches | get cycle)} } | into record
        assert equal $actual $expected
        print 'ISU counters and Pulse events agree for all 16 input combinations.'
    } finally {
        cd $original
        rm --recursive $work
    }
}
