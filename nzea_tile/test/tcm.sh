#!/usr/bin/env bash
set -euo pipefail
root=$PWD
objdump=$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ { print $2 }')/bin/llvm-objdump
for profile in check direct; do
    out=build/tcm/$profile
    flags=()
    cached=1
    if [[ $profile == direct ]]; then
        flags=(--icache none --dcache none)
        cached=0
    fi
    mkdir -p "$out"
    timeout 75s just dump --target tile --isa riscv32i --flow yosys --tcm true "${flags[@]}" --outDir "$out"
    if [[ $profile == direct ]]; then
        (
            cd "$out"
            iverilog -g2012 -s local_ram_tb -o local_ram.vvp -f filelist.f "$root/nzea_tile/test/local_ram_tb.sv"
            timeout 4s vvp local_ram.vvp | tee local_ram.log
            grep -q '^LocalRam PASS' local_ram.log
        )
    fi
    for test in tcm_step tcm_irq; do
        bash nzea_core/test/asm/build-elf.sh "$test" riscv32i "$out"
        (
            cd "$out"
            elf=$test-riscv32i.elf
            sha256sum "$elf" | tee "$test.sha256"
            "$objdump" -d "$elf" > "$test.dis"
            llvm-objcopy -O binary --only-section=.text "$elf" "$test.bin"
            od -An -v -w4 -tx4 "$test.bin" > "$test.hex"
            args=("-P$test.WORDS=$(wc -l < "$test.hex")")
            if [[ $test == tcm_step ]]; then args+=("-P$test.CACHED=$cached"); fi
            iverilog -g2012 -s "$test" "${args[@]}" -o "$test.vvp" -f filelist.f "$root/nzea_tile/test/$test.sv"
            for mode in 0 1 2; do
                log=$test-$mode.log
                timeout 8s vvp "$test.vvp" +mode=$mode | tee "$log"
                grep -Eq "^(TCM|IRQ) PASS mode=$mode " "$log"
            done
        )
    done
done
