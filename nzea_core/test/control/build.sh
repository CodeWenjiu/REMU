#!/usr/bin/env bash
set -euo pipefail
src=nzea_core/test/control
out=build/control
mkdir -p "$out"
foc=report/2026-12-04/foc-2026-11-23
sed '/^static inline void uart_putc/,$d' "$foc/foc.cpp" > "$out/foc_kernel.h"
flags=(-O2 -ffp-contract=off -fno-exceptions -fno-rtti -I"$foc" -I"$out")
g++ "${flags[@]}" "$src/step.cpp" -o "$out/reference"
"$out/reference" > "$out/expected.txt"
bindir=$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ { print $2 }')/bin
for isa in rv32im rv32imf; do
    dir=$out/$isa
    mkdir -p "$dir"
    abi=ilp32f
    libs=()
    if [[ $isa == rv32im ]]; then
        abi=ilp32
        libdir=${RV32IM_LIBDIR:-$(rustc --print target-libdir --target riscv32im-unknown-none-elf)}
        libs=("$libdir"/libcompiler_builtins-*.rlib)
        [[ -f ${libs[0]} ]] || { echo 'Set RV32IM_LIBDIR to the riscv32im-unknown-none-elf Rust target lib directory' >&2; exit 1; }
    fi
    clang++ --target=riscv32-unknown-elf -march="$isa" -mabi="$abi" -ffreestanding -mno-relax "${flags[@]}" -c "$src/step.cpp" -o "$dir/step.o"
    rust-lld -flavor gnu -T "$src/step.ld" -o "$dir/step.elf" "$dir/step.o" "${libs[@]}"
    "$bindir/llvm-objdump" -d "$dir/step.elf" > "$dir/step.dis"
    llvm-objcopy -O binary "$dir/step.elf" "$dir/step.bin"
    od -An -v -w4 -tx4 "$dir/step.bin" > "$dir/step.hex"
    sha256sum "$dir/step.elf" | tee "$dir/step.sha256"
    llvm-size -A "$dir/step.elf" | tee "$dir/step.size"
done
