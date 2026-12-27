#!/usr/bin/env nu

use ../../crates/nzea/core/tests/control/build.nu
use ../../crates/nzea/core/tests/control/run-core.nu

def main [
  --isa: string = "riscv32im"
  --profiles: string = "baseline,area,ppa,freq,ipc"
  --clk-mhz: int = 1000
  --skip-sta
  --control
] {
  let list = $profiles | split row "," | each { str trim } | where { is-not-empty }
  let root = $"build/profiles/($isa)"
  mkdir $root

  if $control {
    build
  }

  let rows = ($list | each { |profile|
    let out_dir = $"($root)/($profile)"
    let synth_dir = $"($out_dir)/synth"
    ^just dump --target core --flow yosys --isa $isa --profile $profile --outDir $out_dir

    let sta = if $skip_sta {
      { area_um2: null, seq_area_um2: null, dff_count: null, slack_ns: null, fmax_mhz: null }
    } else {
      with-env { CLK_FREQ_MHZ: ($clk_mhz | into string) } {
        ^nu synth/flow/synth.nu --target core --isa $isa $out_dir $synth_dir
        ^nu synth/flow/sta.nu --target core --isa $isa $synth_dir NzeaCore
      }

      let stat_text = open --raw ($synth_dir | path join "synth_stat.txt")
      let area_line = $stat_text | lines | where { str contains "Chip area for module" } | last
      let area = ($area_line | parse -r ':\s+([0-9.]+)' | get capture0.0 | into float)

      let seq_line = $stat_text | lines | where { str contains "of which used for sequential elements" } | last
      let seq_area = ($seq_line | parse -r ':\s+([0-9.]+)' | get capture0.0 | into float)

      let dff_count = (
        $stat_text
        | lines
        | where { $in =~ '^\s*[0-9]+\s+[0-9.E+\-]+\s+DFF' }
        | each { str trim | split row -r '\s+' | first | into int }
        | math sum
      )

      let rpt_lines = open --raw ($synth_dir | path join "NzeaCore.rpt") | lines
      let setup_line = $rpt_lines | where { ($in | str contains "| core_clock") and ($in | str contains "| max") } | first
      let cols = $setup_line | split row "|" | each { str trim }
      {
        area_um2: $area
        seq_area_um2: $seq_area
        dff_count: $dff_count
        slack_ns: ($cols | get 7 | into float)
        fmax_mhz: ($cols | get 8 | into float)
      }
    }

    let ctrl = if not $control {
      { control_cycles: null, foc_cycles: null, contact_cycles: null }
    } else {
      let short_isa = $isa | str replace "riscv" "rv"
      let tag = $"profile-($profile)"
      let check_dir = $root | path join $profile control-rtl
      ^just dump --target core --flow yosys --isa $isa --profile $profile --keep-ports --outDir $check_dir
      run-core $check_dir $tag $short_isa
      let log = open --raw $"build/control/($tag)/run.log" | lines
      let done_line = $log | where { $in starts-with "done " } | last
      let total = ($done_line | parse -r 'cycles=([0-9]+)' | get capture0.0 | into int)
      let steps = $log | where { $in starts-with "step " } | each { split words | last | into int }
      {
        control_cycles: $total
        foc_cycles: (if ($steps | length) >= 8 { $steps | skip 1 | first 3 | math sum } else { null })
        contact_cycles: (if ($steps | length) >= 8 { $steps | skip 5 | first 3 | math sum } else { null })
      }
    }

    {
      profile: $profile
      isa: $isa
      area_um2: $sta.area_um2
      seq_area_um2: $sta.seq_area_um2
      dff_count: $sta.dff_count
      slack_ns: $sta.slack_ns
      fmax_mhz: $sta.fmax_mhz
      control_cycles: $ctrl.control_cycles
      foc_cycles: $ctrl.foc_cycles
      contact_cycles: $ctrl.contact_cycles
    }
  })

  $rows | to json --indent 2 | save -f ($root | path join "summary.json")
  print ($rows | table)
}
