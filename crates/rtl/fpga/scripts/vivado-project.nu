#!/usr/bin/env -S nu --no-config-file

source chips.nu

def project-files [dir: path, name: string, suffix: string] {
    let manifest = $dir | path join $name
    if not ($manifest | path exists) { return [] }
    open --raw $manifest | lines | str trim | where { $in ends-with $suffix } | each {|entry|
        let file = $dir | path join $entry
        if not ($file | path exists) { error make {msg: $"Missing file ($file) from ($manifest)"} }
        $file
    }
}

def main [--board: string = 'lxb_artix7', --isa: string = 'riscv32i'] {
    let info = board_info $board
    let rtl = fpga_rtl_dir $board $isa
    let dir = $rtl | path join vivado
    let sv = project-files $rtl filelist.f .sv
    let sources = if ($sv | is-empty) { glob ($rtl | path join '*.sv') | sort } else { $sv }
    if ($sources | is-empty) {
        error make {msg: $"No RTL in ($rtl). Run just dump --target fpga --board ($board) --isa ($isa)"}
    }
    let xdc = project-files $rtl xcdfiles.f .xdc
    let ip = project-files $rtl ipfiles.f .tcl
    let debug = $rtl | path join ila_debug.tcl
    let project = [
        'cd [file dirname [file normalize [info script]]]'
        'close_project -quiet'
        $"create_project nzea_fpga -force -part ($info.part)"
        ...($sources | each {|p| $"read_verilog -sv {($p)}" })
        ...($xdc | each {|p| $"read_xdc {($p)}" })
        ...($ip | each {|p| $"source {($p)}" })
        $"set_property top ($info.top_module) [current_fileset]"
        'set_property source_mgmt_mode None [current_project]'
        'set_property strategy Performance_ExplorePostRoutePhysOpt [get_runs impl_1]'
        'set_property STEPS.PLACE_DESIGN.ARGS.DIRECTIVE ExtraTimingOpt [get_runs impl_1]'
        'set_property STEPS.ROUTE_DESIGN.ARGS.DIRECTIVE AggressiveExplore [get_runs impl_1]'
        'set_property STEPS.POST_ROUTE_PHYS_OPT_DESIGN.ARGS.DIRECTIVE AggressiveExplore [get_runs impl_1]'
        (if ($debug | path exists) { $"set_property STEPS.OPT_DESIGN.TCL.PRE {($debug)} [get_runs impl_1]" })
        'if {[llength [list_property [get_runs impl_1] STEPS.WRITE_BITSTREAM.ARGS.BIN_FILE]]} {
    set_property STEPS.WRITE_BITSTREAM.ARGS.BIN_FILE true [get_runs impl_1]
}
launch_runs synth_1
wait_on_run synth_1
if {[get_property PROGRESS [get_runs synth_1]] ne "100%"} { error "Synthesis failed" }
launch_runs impl_1 -to_step write_bitstream
wait_on_run impl_1
if {[get_property PROGRESS [get_runs impl_1]] ne "100%"} { error "Implementation failed" }
file copy -force [file join [get_property DIRECTORY [get_runs impl_1]] [get_property top [current_fileset]].bit] nzea_fpga.bit'
    ]
    if ($dir | path exists) { rm --recursive $dir }
    mkdir $dir
    $project | compact | str join (char nl) | save ($dir | path join build_all.tcl)
    'cd [file dirname [file normalize [info script]]]
set bitstream [file normalize nzea_fpga.bit]
if {![file exists $bitstream]} { error "Bitstream missing. Run build_all.tcl first" }
open_hw_manager
connect_hw_server
set done 0
foreach hw_target [get_hw_targets] {
    current_hw_target $hw_target
    if {[catch {open_hw_target}]} { continue }
    foreach hw_dev [get_hw_devices] {
        if {[string first [get_property PART $hw_dev] @PART@] != 0} { continue }
        current_hw_device $hw_dev
        set_property PROGRAM.FILE $bitstream $hw_dev
        set ltx [glob -nocomplain [pwd]/nzea_fpga.runs/impl_1/*.ltx]
        if {[llength $ltx] > 0} { set_property PROBES.FILE [lindex $ltx 0] $hw_dev }
        program_hw_devices $hw_dev
        set done 1
        break
    }
    close_hw_target
    if {$done} { break }
}
close_hw_manager
if {!$done} { error "No hardware device of part @PART@ found" }
puts "INFO: FPGA @PART@ programmed."
' | str replace --all '@PART@' $info.part | save ($dir | path join program.tcl)
    print $"Vivado project scripts generated at ($dir)"
}
