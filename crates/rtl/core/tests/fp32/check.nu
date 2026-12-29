#!/usr/bin/env -S nu --no-config-file

const here = path self .

use ../../src/fp/hardfloat.nu [root out unpack prepare]

def reference [work: path] {
    let soft = $work | path join SoftFloat-3e
    let lib = $soft | path join build Linux-x86_64-GCC
    ^make -C $lib -s -j4 SPECIALIZE_TYPE=ARM-VFPv2-defaultNaN
    ^gcc -O2 -Wall -Wextra -I ($soft | path join source include) ($here | path join vectors.c) ($lib | path join softfloat.a) -o vectors
    ^./vectors out> vectors.txt
}

def main [] {
    let original = $env.PWD
    let work = mktemp --directory --tmpdir-path /tmp nzea-fp32-XXXXXXXX
    try {
        cd $work
        unpack $work HardFloat-1 SoftFloat-3e
        reference $work
        let rtl = prepare $work
        ^iverilog -g2012 -gstrict-expr-width -s probe_tb -o probe.vvp $rtl ($here | path join probe_tb.sv)
        ^timeout 180s vvp probe.vvp
        cd $root
        let synth = $out | path join synth
        mkdir $synth
        with-env {HDL_DIR: $work, SYNTH_DIR: $synth, DESIGN: Fp32Probe} {
            ^yosys -q -g -l ($synth | path join yosys.log) -c synth/yosys/yosys.tcl
        }
        ^nu --no-config-file synth/flow/sta.nu $synth Fp32Probe
    } finally {
        cd $original
        rm --recursive $work
    }
}
