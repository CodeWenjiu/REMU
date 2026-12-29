#!/usr/bin/env -S nu --no-config-file

# Read signals immediately before the rising edge of a recorded retirement.
def main [
    run: path       # Run directory or manifest.json
    commit: int     # One-based retirement sequence in the run
    --scope: string # Pulse scope or unique glob, defaults to the recorded top
    --signals: string = clock # Comma-separated physical or logical signal names
    --radix: string = hex
    --json
] {
    let file = if ($run | path type) == dir { $run | path join manifest.json } else { $run }
    let manifest = open --raw $file | from json
    if $manifest.schema? != 'remu-artifacts/1' or ($manifest.nodes? | length) != 1 {
        error make {msg: 'Expected a single-node remu artifact manifest'}
    }
    let wave = $manifest.nodes.0.wave?
    if $wave == null {
        error make {msg: 'No waveform recorded. Capture a --wave-window containing the requested retirement.'}
    }
    let sample = $wave.samples | where {|s| $s.0 == $commit } | get --optional 0
    if $sample == null {
        error make {msg: $'Commit ($commit) was not recorded in cycles ($wave.first_cycle)..($wave.last_cycle)'}
    }
    let tick = $wave.first_pre_edge_tick + ($sample.2 - $wave.sample_origin) * $wave.ticks_per_cycle
    let dir = $file | path dirname
    let scope = $scope | default $wave.top?
    if $scope == null {
        error make {msg: 'This manifest has no waveform top. Supply --scope to select the signals.'}
    }
    let trace = if $wave.trace? != null and ($dir | path join $wave.trace | path exists) {
        [--trace ($dir | path join $wave.trace)]
    } else { [] }
    let output = if $json { [--json] } else {
        print --stderr $'Commit ($commit) at cycle ($sample.1), tick ($tick)'
        []
    }
    exec just pulse --wave ($dir | path join $wave.path) value --scope $scope --at $'($tick)t' --signals $signals --radix $radix ...$trace ...$output
}
