#!/usr/bin/env nu

use std/assert
use ../trajectory.nu *
use ../plot.nu comparison

def f32 [value: float] {
    let bits = $value | math abs | into binary | into int
    let exponent = ($bits bit-shr 52) - 1023
    if $exponent < -150 { return 0 }
    let shift = 29 + ([0 (-126 - $exponent)] | math max)
    let significand = ($bits bit-and 0xfffffffffffff) + (1 bit-shl 52)
    let high = $significand bit-shr $shift
    # IEEE 754 round-to-nearest, ties-to-even, including binary32 subnormals.
    let rounded = ($significand + (1 bit-shl ($shift - 1)) - 1 + ($high bit-and 1)) bit-shr $shift
    let magnitude = $rounded + ([0 ($exponent + 126)] | math max) * (1 bit-shl 23)
    assert ($magnitude < 0x7f800000) 'Out of binary32 range'
    if ($value | into binary | into int --signed) < 0 { -1 * $magnitude } else { $magnitude }
}

def replay [rows: table, base: table, lag: int] {
    verify $rows $lag
    let commands = [...(joints cmd) gripper_ctrl]
    let controls = [...(joints applied) gripper_applied_ctrl]
    let inputs = [waypoint_id ...(xyz ref) ...$commands]
    let before = (joints meas_before) ++ (xyz meas_before)
    let states = if $lag == 0 { $before ++ (joints meas_after) ++ (xyz meas_after) } else { $before }
    for k in 0..<$count {
        let row = $rows | get $k
        let ref = $base | get $k
        let t = $row.t_sample_s
        let message = $'Replay lag ($lag) tick ($k)'
        for key in [t_sample_s t_end_s] {
            assert (((($row | get $key) - ($ref | get $key)) | math abs) <= 1e-6) $message
        }
        assert equal ($row | select ...$inputs) ($ref | select ...$inputs) $message
        if $lag == 0 or $k == 0 {
            assert equal ($row | select ...$states) ($ref | select ...$states) $message
        }
        assert ((($row.t_issue_s - $t) | math abs) <= 1e-6) $message
        assert ((($row.t_apply_s - $t) | math abs) <= 1e-6) $message
        if $k >= $lag {
            let issued = $rows | get ($k - $lag) | get t_issue_s
            assert ((($row.t_apply_s - $issued - $lag * $dt) | math abs) <= 1e-6) $message
        }
        let source = $base | get ([0 ($k - $lag)] | math max)
        let actual = $row | select ...$controls | values | each { |v| f32 $v }
        let expected = $source | select ...$commands | values | each { |v| f32 $v }
        assert equal $actual $expected $message
    }
}

def transition [base: table, zero: table, delay: table] {
    let changes = joints cmd | each { |key|
        let change = ($base | get $start | get $key) - ($base | get ($start - 1) | get $key)
        {key: ($key | str replace cmd applied), change: ($change | math abs)}
    }
    let key = $changes | sort-by change | last | get key
    let a = $delay | get $start
    let b = $delay | get ($start + 1)
    let old = $a | get $key
    let new = $b | get $key
    assert ((f32 $old) != (f32 $new)) 'Command 125 did not change the target'
    print $'Command ($start) issued at ($a.t_issue_s) s, applied at ($zero | get $start | get t_apply_s) s and ($b.t_apply_s) s. ($key) changed from ($old) to ($new).'
}

def main [r3: path, a: path, b: path, output: path] {
    protect-inputs $output [$r3 $a $b]
    let base = read-trace $r3
    let zero = read-trace $a --replay
    let delay = read-trace $b --replay
    verify $base 0
    replay $zero $base 0
    replay $delay $base 1
    assert (($base | skip $start | select ...(xyz ref) | uniq | length) > 1) 'Static reference'
    transition $base $zero $delay
    let normal = measure '零延迟' ($zero | skip $start) meas_before
    let late = measure '延迟一周期（16 ms）' ($delay | skip $start) meas_before
    let dr = ($late.rms - $normal.rms) | into string -d 6
    let dp = ($late.peak - $normal.peak) | into string -d 6
    let delta = $'延迟组 − 零延迟组：RMS ($dr) mm，峰值 ($dp) mm'
    print $delta
    comparison $output ($base | skip $start | get t_sample_s) [$normal $late] $delta
}
