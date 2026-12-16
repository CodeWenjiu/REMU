#!/usr/bin/env bash
# Assemble a core-level difftest program (`nzea_core/test/asm/<name>.S`) for one ISA into an ELF under
# `build/asm/`. Invoked by the `asm-elf` recipe; the run belongs to remu's own shell (the program's header
# carries the command).
set -euo pipefail
name="$1"
target="${2:-riscv32im}"
src="nzea_core/test/asm/$name.S"
dir="${3:-build/asm}"
mkdir -p "$dir"
out="$dir/$name-$target"
case "$target" in
riscv32imf) triple=riscv32-unknown-none-elf; abi=ilp32f ;;
riscv32i|riscv32im) triple=riscv32-unknown-none-elf; abi=ilp32 ;;
riscv64i|riscv64im) triple=riscv64-unknown-none-elf; abi=lp64 ;;
*) echo "asm-elf: unsupported target '$target' (want riscv32i, riscv32im, riscv32imf, riscv64i or riscv64im)" >&2; exit 1 ;;
esac
march="rv${target#riscv}"
clang -target "$triple" -march="$march" -mabi="$abi" -mno-relax -c "$src" -o "$out.o"
printf 'OUTPUT_ARCH(riscv)\nENTRY(_start)\nSECTIONS {\n  . = 0x80000000;\n  .text : { *(.text*) }\n  .rodata : { *(.rodata*) }\n}\n' > "$out.ld"
rust-lld -flavor gnu -T "$out.ld" -o "$out.elf" "$out.o"
echo "built $out.elf"
