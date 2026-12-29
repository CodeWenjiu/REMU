#!/usr/bin/env nu

use build.nu
use run-core.nu
use compare.nu

def main [--rust, --reference: path, --out: path] {
    let root = $out | default (if $rust { 'build/rust/control' } else { 'build/control' })
    let front = $env.CONTROL_FRONT? | default 'coupled'
    if $front not-in [coupled ibuf2 ibuf4 ibuf8 flow2 flow4 flow8] { error make {msg: $'Unknown control frontend ($front)'} }
    let preset = $env.CONTROL_PRESET? | default ''
    if $preset != '' {
        if $preset not-in [baseline area ppa freq ipc] { error make {msg: $'Unknown core preset ($preset)'} }
        if ($env.CONTROL_FRONT? | is-not-empty) or ($env.CONTROL_PROFILES? | is-not-empty) or $env.CONTROL_DIRECTION? == '1' or $env.CONTROL_RAS? == '1' {
            error make {msg: 'CONTROL_PRESET selects the complete core policy, including the frontend'}
        }
    }
    let subdir = if $preset != '' { $'preset-($preset)' } else if $front != 'coupled' { $front } else { '' }
    let out = $root | path join $subdir
    let reference = if $reference != null { $reference | path join $subdir }
    if $reference != null and ($reference | path expand) == ($out | path expand) {
        error make {msg: 'Reference and output directories must be different'}
    }
    let profiles = [[name isa bpu];
        [im rv32im 'bimodal:64:4']
        [f rv32imf 'bimodal:64:4']
        [btb rv32im 'bimodal:64:16']
        [ras rv32im 'bimodal:64:16+ras:8']
        [pht rv32im 'bimodal:128:16+ras:8']
        [smallras rv32im 'bimodal:64:4+ras:2']
        [pair rv32im 'bimodal:64:4+ras:2+predecode:pair+btb:regs']
        [jumps rv32im 'bimodal:64:4+ras:2+predecode:both+btb:regs']
    ]
    let count = if $env.CONTROL_RAS? == '1' { $profiles | length } else { 2 }
    let direction = [[name isa bpu];
        [low rv32im 'bimodal:64:8+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional']
        [plain rv32im 'bimodal:64:32+ras:2+returns:4+predecode:both']
        [split rv32im 'bimodal:64:32+ras:2+returns:4+predecode:both+index:xor+targets:split']
        [cond rv32im 'bimodal:64:32+ras:2+returns:4+predecode:both+index:xor+targets:conditional']
        [gshare rv32im 'gshare:64:32:6+ras:2+returns:4+predecode:both+index:xor+targets:conditional']
        [tage rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional']
        [wide rv32im 'bimodal:512:32+pht:regs+ras:2+returns:4+predecode:both+index:xor+targets:conditional']
        [wideg rv32im 'gshare:512:32:9+pht:regs+ras:2+returns:4+predecode:both+index:xor+targets:conditional']
        [pipe rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe']
        [two rv32im 'bimodal:64:32+ras:2+returns:4+predecode:both+index:xor+targets:conditional+ways:2']
        [spec rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe+history:spec']
        [both rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe+history:spec+ways:2']
        [gspec rv32im 'gshare:64:32:6+ras:2+returns:4+predecode:both+index:xor+targets:conditional+history:spec']
        [four rv32im 'bimodal:64:32+ras:2+returns:4+predecode:both+index:xor+targets:conditional+ways:4']
        [full rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe+history:spec+ways:4']
        [low4 rv32im 'bimodal:64:8+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+ways:4']
        [compact rv32im 'tage:64:8:3:2:8/4/5,8/8/6+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+snapshots:4+lookup:staged']
        [staged rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe+history:spec+ways:4+lookup:staged']
        [stage8 rv32im 'tage:64:8:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe+history:spec+btb:regs+snapshots:4+lookup:staged']
        [inline8 rv32im 'tage:64:8:3:2:8/4/5,8/8/6+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+snapshots:4']
        [compact2 rv32im 'tage:64:8:3:2:8/4/5,8/8/6+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+snapshots:2+lookup:staged']
        [fast8 rv32im 'tage:32:8:3:2:8/4/5+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+snapshots:4+lookup:staged']
        [fill4 rv32im 'bimodal:64:32+ras:2+returns:4+predecode:both+index:xor+targets:conditional+ways:4+fill:pipe']
        [filltage rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe+history:spec+ways:4+lookup:staged+fill:pipe']
        [early4 rv32im 'bimodal:64:32+ras:2+returns:4+predecode:both+index:xor+targets:conditional+ways:4+fill:pipe+restart:early']
        [earlytage rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe+history:spec+ways:4+lookup:staged+fill:pipe+restart:early']
        [ahead rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe+history:spec+ways:4+lookup:staged+fill:pipe+restart:early+read:ahead']
        [cpage rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe+history:spec+ways:4+lookup:staged+fill:pipe+restart:early+target:page']
        [apage rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+index:xor+targets:conditional+train:pipe+history:spec+ways:4+lookup:staged+fill:pipe+restart:early+read:ahead+target:page']
        [early8 rv32im 'tage:64:8:3:2:8/4/5,8/8/6+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+snapshots:4+lookup:staged+restart:early']
        [reg4 rv32im 'bimodal:64:32+ras:2+returns:4+predecode:both+btb:regs+targets:conditional+ways:4+fill:pipe']
        [mid4 rv32im 'bimodal:64:16+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+ways:4+fill:pipe']
        [fast4 rv32im 'bimodal:64:8+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+ways:4+fill:pipe']
        [midtage rv32im 'tage:64:16:3:2:8/4/5,8/8/6+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+snapshots:4+lookup:staged+ways:4+fill:pipe']
        [base16 rv32im 'bimodal:64:16+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+ways:4']
        [base16t rv32im 'tage:64:16:3:2:8/4/5,8/8/6+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+snapshots:4+lookup:staged+ways:4']
        [pair32 rv32im 'bimodal:64:32+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+ways:4+fill:pipe']
        [pair32t rv32im 'tage:64:32:3:2:8/4/5,8/8/6+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+snapshots:4+lookup:staged+ways:4+fill:pipe']
        [v16 rv32im 'tage:64:16:3:2:8/4/5,8/8/6+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+snapshots:4+lookup:staged+ways:4+fill:pipe+restart:early']
        [v32 rv32im 'tage:64:32:3:2:8/4/5,8/8/6+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+snapshots:4+lookup:staged+ways:4+fill:pipe+restart:early']
        [vboth rv32im 'tage:64:32:3:2:8/4/5,8/8/6+ras:2+returns:4+predecode:both+btb:regs+targets:conditional+train:pipe+snapshots:4+lookup:staged+ways:4+fill:pipe+restart:early']
        [vxor rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:both+btb:regs+targets:conditional+train:pipe+history:spec+ways:4+lookup:staged+fill:pipe+restart:early+index:xor']
        [vshort rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+history:spec+ways:4+lookup:staged+fill:pipe+restart:early+index:xor+snapshots:4']
        [wfour rv32im 'tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+predecode:pair+btb:regs+targets:conditional+train:pipe+history:resolved+ways:4+lookup:staged+fill:pipe+restart:early+index:xor']
    ]
    let selected = if ($env.CONTROL_PROFILES? | is-not-empty) {
        let all = $profiles | append $direction | append {name: imc, isa: rv32imc, bpu: off}
        $env.CONTROL_PROFILES | split row ',' | each { |name|
            let found = $all | where name == $name
            if ($found | is-empty) { error make {msg: $'Unknown control profile ($name)'} }
            $found | first
        }
    } else if $env.CONTROL_DIRECTION? == '1' { $profiles | first $count | append $direction } else { $profiles | first $count }
    let a0 = $env.A0_RTL? | is-not-empty
    let targets = $selected | get isa | append (if $a0 { [rv32im] } else { [] }) | uniq
    build --out $out --isa ($targets | str join ',')
    mut runs = []
    if $a0 {
        run-core $env.A0_RTL a0 rv32im --out $out
        $runs ++= [a0]
    }
    for profile in $selected {
        let rtl = $out | path join $'rtl-($profile.name)' | path expand
        let target = $profile.isa | str replace 'rv' 'riscv'

        let policy = if $preset != '' { [--profile $preset] } else { [--front $front --bpu $profile.bpu] }
        ^timeout 45s just dump --keep-ports --target core --flow yosys --isa $target ...$policy --outDir $rtl
        run-core $rtl $profile.name $profile.isa --out $out
        if $reference != null {
            for file in [step.hex outputs.txt commit.txt execute.txt] {
                ^cmp ($reference | path join $profile.name $file) ($out | path join $profile.name $file)
            }
            print $'($profile.name): program, outputs, retirement and cycle-stamped execution match the reference.'
        }
        $runs ++= [$profile.name]
    }
    compare --out $out $runs.0 ...($runs | skip)
}
