use std/assert

export const here = path self .
export const dt = 0.016
export const start = 125
export const count = 475

export def finite [x: number] {
    (($x | into float | math abs | into binary | into int) bit-shr 52) != 2047
}

export def point [row: record, name: string] {
    [x y z] | each { |axis| $row | get $'($axis)_($name)_m' | into float }
}

export def distance [a: list, b: list] {
    $a | zip $b | each { |p| ($p.0 - $p.1) ** 2 } | math sum | math sqrt
}

export def reference [lines: list<string>] {
    let rows = $lines | skip until { |s| $s starts-with 'tick,phase,' } | str join (char nl) | from csv --no-infer
    assert equal ($rows | length) $count
    $rows
}

export def timing [row: record, k: int] {
    assert equal ($row.tick | into int) $k
    assert equal $row.phase (if $k < $start { 'settle' } else { 'motion' }) $'Phase at tick ($k)'
    let t = $row.t_sample_s | into float
    let end = $row.t_end_s | into float
    assert ((($t - $k * $dt) | math abs) <= 1e-6) $'Start at tick ($k)'
    assert ((($end - ($k + 1) * $dt) | math abs) <= 1e-6) $'End at tick ($k)'
}

export def joints [name: string] {
    1..7 | each { |n| $'q_($name)_($n)_rad' }
}

export def xyz [name: string] {
    [x y z] | each { |a| $'($a)_($name)_m' }
}

export def read-trace [path: path, --replay, --raw] {
    let csv = open --raw $path | str trim --left --char (char -u feff)
    let header = $csv | lines | first | from csv --noheaders | first | values
    assert equal ($header | uniq | length) ($header | length) $'Duplicate columns in ($path)'
    let rows = $csv | from csv --no-infer
    assert equal ($rows | length) $count $'Sample count in ($path)'
    let ids = [tick waypoint_id issued_id applied_id]
    let extra = if $replay { [t_issue_s t_apply_s gripper_applied_ctrl ...(joints applied)] } else { [] }
    let required = [phase ...$ids t_sample_s t_end_s ...(xyz ref) ...(joints cmd) gripper_ctrl
        ...(joints meas_before) ...(xyz meas_before) ...(joints meas_after) ...(xyz meas_after) ...$extra]
    let missing = $required | where { |key| $key not-in $header }
    assert ($missing | is-empty) $'Missing columns in ($path) ($missing | to nuon)'
    let fields = if $raw { $header } else { $required }
    let numeric = $fields | where { |key| $key not-in [phase ik_status] and $key not-in $ids }
    $rows | enumerate | each { |pair|
        let row = $pair.item
        let numbers = $row | select ...$ids | values | each { |id|
            assert ($id =~ '^-?[0-9]+$') $'Invalid ID at tick ($pair.index) in ($path)'
            $id | into int
        }
        let floats = $row | select ...$numeric | values | each { |v|
            let value = $v | into float
            assert (finite $value) $'Non-finite value ($v) at tick ($pair.index) in ($path)'
            $value
        }
        if $raw { $row } else {
            ($ids ++ $numeric) | zip ($numbers ++ $floats) | each { |p| {($p.0): $p.1} } | into record | merge {phase: $row.phase}
        }
    }
}

export def measure [name: string, rows: table, field: string] {
    let errors = $rows | each { |row| 1000 * (distance (point $row ref) (point $row $field)) }
    let rms = $errors | each { |v| $v * $v } | math avg | math sqrt
    assert (finite $rms)
    let peak = $errors | math max
    let index = $errors | enumerate | where item == $peak | first | get index
    let row = $rows | get $index
    print $'($name)  RMS ($rms | into string -d 6) mm  peak ($peak | into string -d 6) mm  tick ($row.tick)  t = ($row.t_sample_s) s'
    {name: $name, values: $errors, rms: $rms, peak: $peak, index: $index}
}


export def verify [rows: table, lag: int, --raw] {
    let before = (joints meas_before) ++ (xyz meas_before)
    let after = (joints meas_after) ++ (xyz meas_after)
    for k in 0..<$count {
        let row = $rows | get $k
        timing $row $k
        assert equal ($row.issued_id | into int) $k
        assert equal ($row.applied_id | into int) ($k - $lag)
        let t = $row.t_sample_s | into float
        assert (((($row.t_end_s | into float) - $t - $dt) | math abs) <= 1e-6) $'Duration at tick ($k)'
        if $k > 0 {
            let prev = $rows | get ($k - 1)
            if $raw {
                assert equal $row.t_sample_s $prev.t_end_s
            } else {
                assert ((($t - $prev.t_end_s) | math abs) <= 1e-6) $'Discontinuous time at tick ($k)'
            }
            let current = $row | select ...$before | values
            let last = $prev | select ...$after | values
            assert equal $current $last $'Discontinuous state at tick ($k)'
        }
    }
}

export def protect-inputs [output: path, inputs: list<path>] {
    if ($output | path exists) {
        let id = ^stat -Lc '%d:%i' $output
        for input in $inputs {
            assert (($id | str trim) != (^stat -Lc '%d:%i' $input | str trim)) 'Output would overwrite input'
        }
    }
}
