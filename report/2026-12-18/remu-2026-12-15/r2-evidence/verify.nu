#!/usr/bin/env nu

use std/assert
use ../trajectory.nu *

def app-output [path: path] {
    open --raw $path | lines | skip until { |s| $s == 'robot_arm: Menagerie Panda (nu=8, nq=9)' } | collect
}

def main [first: path, second: path, --waypoints: path] {
    let lines = app-output $first
    assert equal $lines (app-output $second) 'Application outputs differ'
    for prefix in ['initial commits=0 time_s=0' 'settled commits=125 time_s=2'] {
        let line = $lines | where { |s| $s starts-with $'($prefix) qpos_rad=' } | first
        let q = $line | split row 'qpos_rad=' | last | from json
        assert equal ($q | length) 7
        assert ($q | all { |v| finite $v }) $line
    }
    let goals = if $waypoints == null {
        open --raw ($here | path join r2-evidence record.log) | lines | parse 'demo add_waypoint {xyz}: Some({i})'
            | enumerate | each { |p| assert equal ($p.item.i | into int) $p.index; $p.item.xyz | from json }
    } else {
        open --raw $waypoints | from csv --comment '#' | enumerate | each { |p|
            let fields = $p.item | values
            assert equal ($fields.0 | into int) ($p.index + 1)
            $fields | skip | into float
        }
    }
    assert equal ($goals | length) 4
    let rows = reference $lines
    let refs = $rows | enumerate | each { |p|
        timing $p.item $p.index
        let xyz = point $p.item ref
        assert ($xyz | all { |v| finite $v })
        $xyz
    }
    let ids = $rows | get waypoint_id | into int
    assert equal ($ids | first $start | uniq) [0]
    assert equal ($refs | first $start | uniq | length) 1
    let motion = $ids | skip $start
    assert equal $motion ($motion | sort)
    assert equal ($motion | uniq) [1 2 3 4]
    for i in 1..4 {
        let goal = $goals | get ($i - 1)
        let tick = $start..<$count | where { |k| ($ids | get $k) == $i and ($refs | get $k) == $goal } | first
        print $'Waypoint ($i) first reached at tick ($tick)'
    }
    let length = $refs | zip ($refs | skip) | each { |p| distance $p.0 $p.1 } | math sum
    assert ((finite $length) and $length > 0)
    print $'Both replays agree over 125 + 350 ticks. Reference length ($length | into string -d 6) m.'
}
