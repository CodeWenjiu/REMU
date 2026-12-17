#!/usr/bin/env nu

use build.nu
use run-core.nu
use compare.nu

def main [] {
    build
    mut runs = []
    if ($env.A0_RTL? | is-not-empty) {
        run-core $env.A0_RTL a0 rv32im
        $runs ++= [a0]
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
    let selected = if $env.CONTROL_DIRECTION? == '1' { $profiles | first $count | append $direction } else { $profiles | first $count }
    for profile in $selected {
        let rtl = $'build/control/rtl-($profile.name)'
        let target = $profile.isa | str replace 'rv' 'riscv'
        ^timeout 45s just dump --target core --flow yosys --isa $target --bpu $profile.bpu --outDir $rtl
        run-core $rtl $profile.name $profile.isa
        $runs ++= [$profile.name]
    }
    compare $runs.0 ...($runs | skip)
}
