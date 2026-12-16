#!/usr/bin/env bash
set -euo pipefail
root=$PWD
out="${1:-build/tcm/fp}"
bash nzea_core/test/asm/build-elf.sh fp_retire riscv32imf "$out"
cd "$out"
elf=fp_retire-riscv32imf.elf
sha256sum "$elf" | tee fp_retire.sha256
llvm-objcopy -O binary --only-section=.text "$elf" fp_retire.bin
llvm-objcopy -O binary --only-section=.expected "$elf" expected.bin
od -An -v -w4 -tx4 fp_retire.bin > fp_retire.hex
od -An -v -w8 -tx8 expected.bin > expected.hex
iverilog -g2012 -gstrict-expr-width -s fp_retire -Pfp_retire.WORDS="$(wc -l < fp_retire.hex)" \
    -Pfp_retire.EVENTS="$(wc -l < expected.hex)" -o fp_retire.vvp -f filelist.f "$root/nzea_tile/test/fp_retire.sv"
timeout 8s vvp fp_retire.vvp | tee fp_retire.log
grep -q '^FP PASS ' fp_retire.log
