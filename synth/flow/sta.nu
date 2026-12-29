#!/usr/bin/env -S nu --no-config-file
# iEDA STA over the netlist `synth.nu` wrote: `<design>.rpt` and sta.log into the dump's `synth/`. Needs `PDK_PATH`
# (the flake sets it) and iEDA. `sta.tcl` ends after `report_timing`: a `report_power` afterwards is heavy enough to
# crash the machine.

def main [
  --isa: string = "riscv32i"
  --target: string = "core"
  --platform: string = "yosys"
  synth_dir?: string
  design?: string
  pdk?: string
] {
  let synth_dir = $synth_dir | default $"build/($target)/($platform)/($isa)/synth"
  let design = $design | default (if $target == "tile" { "NzeaTile" } else { "NzeaCore" })
  let pdk = $pdk | default "icsprout55"

  let script_dir = ($env.FILE_PWD? | default ($env.PWD | path join "synth"))
  let sta_dir    = $script_dir | path join ".." "sta"
  let netlist_v = $synth_dir | path join $"($design).netlist.v"
  let sdc_file  = $sta_dir | path join "default.sdc"

  # iEDA's `get_ports` aborts the run when a pattern matches nothing, so whether the design shows the memory clock is
  # stated here: empty for the core, whose netlist has no such port (the SDC then skips the block without querying).
  $env.SRAM_CLK_PORT_NAME = (if $target == "tile" { "ram_clock" } else { "" })

  if not ($netlist_v | path exists) {
    print -e $"Error: ($netlist_v) not found. Run: just sta --isa ($isa) — the synthesis is its first step"
    exit 1
  }

  if ($env.PDK_PATH? | is-empty) or ($env.PDK_PATH == "") {
    print -e "Error: Set PDK_PATH to the PDK directory or enter the default Nix development shell."
    exit 1
  }

  if ((which iEDA | length) == 0) {
    print -e "Error: Install iEDA or enter the default Nix development shell."
    exit 1
  }

  let sta_log = $synth_dir | path join "sta.log"
  ^iEDA -script ($sta_dir | path join sta.tcl) $sdc_file $netlist_v $design $pdk out+err>| tee { save --raw --force $sta_log }
}
