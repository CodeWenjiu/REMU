#!/usr/bin/env -S nu --no-config-file

const here = path self .

export def rust-tool [name: string] {
    let host = ^rustc -vV | lines | parse 'host: {triple}' | first | get triple
    ^rustc --print sysroot | str trim | path join lib rustlib $host bin $name
}

export def disassemble [elf: path, output: path] {
    let objdump = rust-tool llvm-objdump
    ^$objdump -d $elf out> $output
}

export def main [name: string, target: string = 'riscv32im', dir: path = 'build/asm'] {
    let abi = match $target {
        'riscv32imf' => 'ilp32f'
        'riscv32i' | 'riscv32im' => 'ilp32'
        'riscv64i' | 'riscv64im' => 'lp64'
        _ => { error make {msg: $'Unsupported assembly target ($target)'} }
    }
    let triple = ($target | str substring 0..6) + '-unknown-none-elf'
    let march = $target | str replace 'riscv' 'rv'
    let src = $here | path join $'($name).S'
    mkdir $dir
    let out = $dir | path join $'($name)-($target)'
    ^clang -target $triple $'-march=($march)' $'-mabi=($abi)' -mno-relax -c $src -o $'($out).o'
    'OUTPUT_ARCH(riscv)
ENTRY(_start)
SECTIONS {
  . = 0x80000000;
  .text : { *(.text*) }
  .rodata : { *(.rodata*) }
}
' | save --force $'($out).ld'
    let linker = rust-tool rust-lld
    ^$linker -flavor gnu -T $'($out).ld' -o $'($out).elf' $'($out).o'
    print $'built ($out).elf'
}
