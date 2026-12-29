#!/usr/bin/env -S nu --no-config-file

use std/assert
use ../../crates/rtl/core/tests/control/build.nu
use ../../crates/rtl/core/tests/control/run-core.nu
use ../../crates/rtl/core/tests/control/compare.nu
use reports.nu

def setting [name: string] {
    match $name {
        'no-bpu' => [--bpu off]
        'bimodal' => [--bpu 'bimodal:64:4']
        'split' => [--bpu 'bimodal:64:8+targets:split+btb:regs']
        'calls' | 'calls-early' => {
            let timing = if $name == 'calls-early' { 'early' } else { 'registered' }
            [--bpu $'bimodal:64:8+targets:conditional+ras:2+returns:4+btb:regs+predecode:both+target:page+index:xor+restart:($timing)']
        }
        'gshare' => [--bpu 'gshare:64:8:8+history:spec+btb:regs']
        'tage' => [--bpu 'tage:64:8:3:2:8/4/5,8/8/6+history:spec+btb:regs+train:pipe']
        'cq2' => [--cq-depth 2]
        'cq-format' => [--mem 'sb0:cq']
        'native-pc' => [--pc-step native]
        'bypass-commit' | 'bypass-none' => [--bypass ($name | str replace 'bypass-' '')]
        'ibuf2' | 'ibuf4' | 'ibuf8' | 'flow2' | 'flow4' | 'flow8' => [--front $name]
        _ => { error make {msg: $'Unknown core configuration ($name)'} }
    }
}

def policy [name: string] {
    let parts = $name | split row '+'
    let preset = $parts.0 in [baseline area ppa freq ipc]
    let profile = if $preset { $parts.0 } else { 'baseline' }
    let settings = $parts | skip (if $preset { 1 } else { 0 }) | each { |part| setting $part }
    let flags = $settings | each { |pair| $pair.0 }
    assert equal ($flags | uniq) $flags $'Conflicting settings in ($name)'
    [--profile $profile ...($settings | flatten)]
}

def main [
    --isa: string = 'riscv32im'
    --profiles: string                  # Comma-separated presets or single-setting variants from synth/README.md
    --clk-mhz: int = 1000               # ABC and STA target in MHz
    --skip-sta                          # Skip both synthesis and timing analysis
    --control                           # Compare the same firmware on all configurations
] {
    assert ($clk_mhz > 0) 'The target clock must be positive'
    assert ($isa =~ '^riscv(32im?f?|64im?)c?$') 'Invalid RISC-V ISA'
    if $control {
        assert ($isa in [riscv32im riscv32imc riscv32imf]) 'Control supports riscv32im, riscv32imc and riscv32imf'
    }
    let defaults = if $control { 'baseline,cq2,ppa' } else { 'baseline,area,ppa,freq,ipc' }
    let names = $profiles | default $defaults | split row ',' | each { str trim } | where { is-not-empty }
    assert ($names | is-not-empty) 'Select at least one core configuration'
    assert equal ($names | uniq) $names 'Duplicate core configuration'
    let variants = $names | each { |name| {name: $name, args: (policy $name)} }
    if not $skip_sta {
        assert (($env.PDK_PATH? | is-not-empty) and ($env.PDK_PATH | path exists)) 'Set PDK_PATH for synthesis and STA'
        assert equal (which yosys iEDA | length) 2 'Synthesis and STA require yosys and iEDA'
    }

    let parent = 'build/profiles' | path join $isa
    mkdir $parent
    let root = mktemp --directory --tmpdir-path $parent run-XXXXXXXX
    print $'Core comparison: ($root)'
    let control_dir = $root | path join control
    let short_isa = $isa | str replace riscv rv
    {
        isa: $isa, variants: $variants, target_mhz: $clk_mhz
        control: $control, synthesis: (not $skip_sta), power: 'not measured'
        revision: (try { ^git --no-pager rev-parse HEAD | str trim })
        dirty: (try { ^git --no-pager status --porcelain | is-not-empty })
        tools: (which firtool yosys iEDA verilator clang++ rustc | select command path)
        pdk_path: $env.PDK_PATH?, sram_path: $env.SRAM_PATH?, abc_script: $env.ABC_SCRIPT?
    } | to json --indent 2 | save ($root | path join run.json)

    if $control { build --isa $short_isa --out $control_dir }
    for variant in $variants {
        let dir = $root | path join $variant.name
        let args = [--target core --flow yosys --isa $isa ...$variant.args]
        ^just dump ...$args --out-dir $dir
        if $control {
            let rtl = $dir | path join control-rtl
            ^just dump ...$args --keep-ports --out-dir $rtl
            let config = open ($dir | path join resolved-config.json)
            assert equal (open ($rtl | path join resolved-config.json)) ($config | update keepPorts true)
            run-core $rtl $variant.name $short_isa --out $control_dir
            ^cmp ($control_dir | path join $short_isa step.hex) ($control_dir | path join $variant.name step.hex)
        }
    }
    let runs = if $control {
        compare --out $control_dir $names.0 ...($names | skip)
        open ($control_dir | path join summary.json)
    }

    let rows = $variants | each { |variant|
        let dir = $root | path join $variant.name
        let synth = $dir | path join synth
        let timing = if not $skip_sta {
            print $'Synthesizing ($variant.name) at ($clk_mhz) MHz'
            with-env { CLK_FREQ_MHZ: ($clk_mhz | into string) } {
                ^nu --no-config-file synth/flow/synth.nu --target core --isa $isa $dir $synth out> /dev/null
                ^nu --no-config-file synth/flow/sta.nu --target core --isa $isa $synth NzeaCore out> /dev/null
            }
            reports timing $synth
        }
        let run = if $control {
            reports control ($control_dir | path join $variant.name) ($runs | get $variant.name)
        }
        {
            profile: $variant.name, isa: $isa, target_mhz: $clk_mhz
            resolved_config: ($dir | path join resolved-config.json)
            area_um2: $timing.area_um2?, seq_area_um2: $timing.seq_area_um2?, dff_count: $timing.dff_count?
            timing_basis: 'pre-layout core_clock setup', wns_ns: $timing.wns_ns?, slack_ns: $timing.wns_ns?
            tns_ns: $timing.tns_ns?, fmax_mhz: $timing.fmax_mhz?, endpoint: $timing.endpoint?, power_mw: null
            control_cycles: $run.cycles?, retired: $run.retired?
            compressed: $run.compressed?, cross_word: $run.cross_word?
            foc_cycles: $run.foc_cycles?, contact_cycles: $run.contact_cycles?
            estimated_us: (if $control and not $skip_sta { $run.cycles / $timing.fmax_mhz })
            program_sha256: $run.program_sha256?, commit_sha256: $run.commit_sha256?
            synth_report: $timing.synth_report?, sta_report: $timing.sta_report?, control_log: $run.log?
        }
    }
    let summary = $root | path join summary.json
    $rows | to json --indent 2 | save $summary
    print ($rows | select profile area_um2 wns_ns tns_ns fmax_mhz control_cycles estimated_us | table)
    if not $skip_sta { print 'Frequencies and runtimes are pre-layout core_clock estimates.' }
    print $'Power not measured. Summary: ($summary)'
}
