#!/usr/bin/env -S nu --no-config-file

source chips.nu

def run-vivado-tcl [runner: path, tcl: string] {
    if not ($tcl | path exists) {
        error make {msg: $"Missing ($tcl) in ($env.PWD)"}
    }
    print $"Running Vivado: ($tcl) in ($env.PWD)"
    ^$runner vivado -mode batch -source $tcl -nolog -nojournal
}

def main [
    --board: string = 'lxb_artix7'
    --isa: string = 'riscv32i'
    --build-only
    --program-only
] {
    let info = board_info $board
    let dir = fpga_rtl_dir $board $isa | path join vivado
    if not ($dir | path exists) {
        error make {msg: $"No project at ($dir). Run just dump --target fpga --board ($board) --isa ($isa), then just fpga build ($board) ($isa)"}
    }
    let runner = vivado-env
    cd $dir
    if not $program_only { run-vivado-tcl $runner build_all.tcl }
    if not $build_only { run-vivado-tcl $runner program.tcl }
    print $"Vivado flow finished for ($info.board)."
}
