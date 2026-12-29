#!/usr/bin/env -S nu --no-config-file

use program.nu
const here = path self .

def main [--out: path = 'build/tcm/arm'] {
    ^timeout 75s just dump --target tile --isa riscv32i --flow verilator --tcm true --icache none --dcache none --out-dir $out
    program arm_io riscv32i $out | ignore
    cd $out
    ^timeout 60s verilator --cc --exe --build -j 4 --top-module NzeaTile -f filelist.f ($here | path join arm_io.cpp)
    for points in [0 8] {
        ^timeout 12s obj_dir/VNzeaTile $points | ^tee $'arm_io-($points).log'
    }
}
