#!/usr/bin/env nu

use std/assert
use ../trajectory.nu *
use ../plot.nu tracking

def main [first: path, second: path, output: path] {
    protect-inputs $output [$first $second]
    ^cmp $first $second
    let rows = read-trace $first --raw
    let refs = reference (open --raw ($here | path join r2-evidence run1.log) | lines)
    let fields = $refs | columns
    assert equal ($rows | select ...$fields) $refs 'Reference differs from R2'
    verify $rows 0 --raw
    let motion = $rows | skip $start
    print $'Motion samples ($motion | length), IK states ($motion | get ik_status | uniq --count | to nuon)'
    measure 'IK residual' $motion cmd | ignore
    let errors = measure 'Tracking' $motion meas_before
    tracking $output $motion $errors
}
