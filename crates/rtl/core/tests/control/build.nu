#!/usr/bin/env -S nu --no-config-file

use ../asm/build-elf.nu [disassemble rust-tool]

const src = path self .
const foc = path self ../../../../../report/2026-12-04/foc-2026-11-23

def builtins [] {
    let libdir = $env.RV32IM_LIBDIR? | default { ^rustc --print target-libdir --target riscv32im-unknown-none-elf | str trim }
    let libs = glob ($libdir | path join 'libcompiler_builtins-*.rlib')
    if ($libs | is-empty) { error make {msg: 'Set RV32IM_LIBDIR to the riscv32im-unknown-none-elf Rust target lib directory'} }
    $libs
}

export def main [--out: path = 'build/control', --isa: string = 'rv32im,rv32imf'] {
    let targets = $isa | split row ',' | uniq
    for target in $targets {
        if $target not-in [rv32im rv32imc rv32imf] { error make {msg: $'Unsupported control ISA ($target)'} }
    }
    let out = $out | path expand
    mkdir $out
    open --raw ($foc | path join foc.cpp) | lines | take while { |line| not ($line starts-with 'static inline void uart_putc') }
        | str join (char nl) | save --force ($out | path join foc_kernel.h)
    let flags = ['-O2' '-ffp-contract=off' '-fno-exceptions' '-fno-rtti' '-I' $foc '-I' $out]
    let source = $src | path join step.cpp
    let linker = rust-tool rust-lld
    cd $out
    ^g++ ...$flags $source -o reference
    ^./reference out> expected.txt
    for isa in $targets {
        let abi = if $isa == 'rv32imf' { 'ilp32f' } else { 'ilp32' }
        let libs = if $abi == 'ilp32' { builtins } else { [] }
        mkdir $isa
        do {
            cd $isa
            ^clang++ --target=riscv32-unknown-elf $'-march=($isa)' $'-mabi=($abi)' -ffreestanding -mno-relax ...$flags -c $source -o step.o
            ^$linker -flavor gnu -T ($src | path join step.ld) -o step.elf step.o ...$libs
            disassemble step.elf step.dis
            ^llvm-objcopy -O binary step.elf step.bin
            ^od -An -v -w4 -tx4 step.bin out> step.hex
        }
        let elf = $isa | path join step.elf
        ^sha256sum $elf | ^tee ($isa | path join step.sha256)
        ^llvm-size -A $elf | ^tee ($isa | path join step.size)
    }
}
