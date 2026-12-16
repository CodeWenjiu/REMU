#!/usr/bin/env bash
set -euo pipefail
out=build/tcm/arm
root=$PWD
timeout 75s just dump --target tile --isa riscv32i --flow verilator --tcm true --icache none --dcache none --outDir "$out"
bash nzea_core/test/asm/build-elf.sh arm_io riscv32i "$out"
cd "$out"
sha256sum arm_io-riscv32i.elf | tee arm_io.sha256
llvm-objcopy -O binary --only-section=.text arm_io-riscv32i.elf arm_io.bin
timeout 60s verilator --cc --exe --build -j 4 --top-module NzeaTile -f filelist.f "$root/nzea_tile/test/arm_io.cpp"
for points in 0 8; do
    timeout 12s obj_dir/VNzeaTile "$points" | tee "arm_io-$points.log"
done
