use std/assert

export def timing [dir: path] {
    let stat = $dir | path join synth_stat.txt
    let rpt = $dir | path join NzeaCore.rpt
    let check = open --raw ($dir | path join synth_check.txt)
    assert ($check | str contains 'Found and reported 0 problems.') $'Check failed in ($dir)/synth_check.txt'
    let cells = open --raw $stat | lines
    let area = $cells | parse -r 'Chip area for module .*NzeaCore.*:\s+([\d.]+)' | get capture0.0 | into float
    let seq = $cells | parse -r 'of which used for sequential elements:\s+([\d.]+)' | get capture0.0 | into float
    let dffs = $cells | parse -r '^\s*(\d+)\s+[\d.E+\-]+\s+DFF' | get capture0 | into int | math sum
    let lines = open --raw $rpt | lines
    let tns = $lines
        | parse -r '^\|\s*core_clock\s*\|\s*max\s*\|\s*(?<tns>[+-]?[0-9.]+)\s*\|$'
        | get 0.tns | into float
    let worst = $lines
        | find --regex '^\|[^|]+\|\s*core_clock\s*\|\s*max\s*\|' --no-highlight
        | each { |line|
            let cols = $line | split row '|' | each { str trim }
            {endpoint: $cols.1, slack: ($cols.7 | into float), mhz: ($cols.8 | into float)}
        }
        | sort-by slack mhz | first
    assert ($worst.mhz > 0 and $area > 0) $'Invalid timing or area in ($dir)'
    {
        area_um2: $area, seq_area_um2: $seq, dff_count: $dffs
        wns_ns: $worst.slack, tns_ns: $tns, fmax_mhz: $worst.mhz, endpoint: $worst.endpoint
        synth_report: $stat, sta_report: $rpt
    }
}

export def control [dir: path, stats: record] {
    let log = $dir | path join run.log
    let done = open --raw $log | lines | parse -r '^done cycles=(?<cycles>\d+) commits=(?<retired>\d+) ' | first
    let retired = $done.retired | into int
    assert equal ($stats.instructions | values | math sum) $retired $'Incomplete retirement trace in ($dir)'
    {
        cycles: ($done.cycles | into int), retired: $retired, log: $log
        compressed: $stats.compressed?, cross_word: $stats.cross_word?
        program_sha256: (open --raw ($dir | path join step.hex) | hash sha256)
        commit_sha256: $stats.sha256, foc_cycles: $stats.foc.total, contact_cycles: $stats.contact.total
    }
}
