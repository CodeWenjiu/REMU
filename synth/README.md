# Comparing Core configurations

Run from the repository root in the development shell. Each invocation uses one
ISA, one firmware image and one clock constraint across all selected variants.

```sh
nix develop
just compare-core --isa riscv32im --profiles baseline,cq2,ppa --clk-mhz 1000
just compare-core --isa riscv32im --profiles baseline,native-pc,bypass-commit,bypass-none,cq-format
just compare-core --isa riscv32im --profiles baseline,cq2,cq-format,cq2+cq-format
just compare-core --isa riscv32imc --profiles baseline,cq2,cq2+ibuf2,ibuf2 --clk-mhz 1000
just compare-core --isa riscv32imc --profiles bimodal,calls,calls-early --clk-mhz 1000
just compare-core --isa riscv32imc --profiles baseline,gshare,tage,gshare+flow2,tage+ibuf2,split --skip-sta
just compare-core --isa riscv32imf --profiles baseline,ppa --skip-sta
```

`just compare-core` defaults to the first command. The control workload supports
`riscv32im`, `riscv32imc` and `riscv32imf`. Use separate invocations for different
ISAs. Their binaries and retirement traces can differ. The IMC workload builds
the control kernel for RV32IMC and links RV32IM soft-float builtins. Its
compressed instruction mix is specific to this binary. `compressed` counts
retired 16-bit instructions and `cross_word` counts 32-bit instructions
starting in the upper half of a four-byte word.

| Name | Generator options |
| --- | --- |
| `baseline`, `area`, `ppa`, `freq`, `ipc` | `--profile <name>` |
| `no-bpu` | `--bpu off` |
| `bimodal` | `--bpu bimodal:64:4` |
| `split` | `--bpu bimodal:64:8+targets:split+btb:regs` |
| `calls`, `calls-early` | `--bpu bimodal:64:8+targets:conditional+ras:2+returns:4+btb:regs+predecode:both+target:page+index:xor` with `+restart:registered` or `+restart:early` |
| `gshare` | `--bpu gshare:64:8:8+history:spec+btb:regs` |
| `tage` | `--bpu tage:64:8:3:2:8/4/5,8/8/6+history:spec+btb:regs+train:pipe` |
| `cq2` | `--profile baseline --cq-depth 2` |
| `cq-format` | `--profile baseline --mem sb0:cq` |
| `native-pc` | `--profile baseline --pc-step native` |
| `bypass-commit`, `bypass-none` | `--profile baseline --bypass commit` or `--bypass none` |
| `ibuf2`, `ibuf4`, `ibuf8` | `--profile baseline --front <name>` with a registered instruction buffer |
| `flow2`, `flow4`, `flow8` | `--profile baseline --front <name>` with an empty-buffer bypass |

The generator validates each combination. See `effective` and `adjustments`
in each variant's `resolved-config.json` for the applied policy. A preset can change several
mechanisms together. The named baseline overrides isolate one setting each.
Join settings with `+` to test their interaction. For example,
`cq2+cq-format` applies both overrides to baseline. A leading preset such as
`ppa+cq2` selects a different starting point. Two settings that override the
same flag, such as `flow2+ibuf4`, are rejected before generating RTL.

CLI presets use sequential fetch for C unless a BPU setting is present.
The control bench selects its history checks from `effective.bpu` in the RTL
configuration. For C it tracks the expanded instruction and the first
prediction offered to the instruction buffer, including any stalled cycles.
It checks the corresponding training counter, lookup evidence and branch
kind at resolution. With speculative history it also compares the history
against resolved outcomes and predictions still in flight.

The underlying script also supports synthesis without the control workload.
It defaults to all five generator presets. Add `--control` for the same behavior
as the recipe. `--skip-sta` skips both Yosys and iEDA.

```sh
nu --no-config-file synth/flow/compare-profiles.nu --isa riscv32im --profiles baseline,area,ppa,freq,ipc
```

## Reading a run

Each run prints its own `build/profiles/<isa>/run-XXXXXXXX/` directory.
`run.json` records the selected flags, Git revision and dirty flag, tool paths,
PDK paths and ABC override. Preserve the source changes separately for a dirty
checkout. `summary.json` is written after all requested checks pass. Its paths
are relative to the repository root.

* The optimized RTL in `<name>/` feeds Yosys. The Verilator testbench uses
  `<name>/control-rtl/` with `--keep-ports` to read internal signals. The flow
  checks that their resolved configurations differ only in `keepPorts`.
* `control/<name>/` holds the firmware copy, `run.log`, `outputs.txt`,
  `commit.txt` and `execute.txt`. Each run must complete eight steps and match
  the host reference's 56 outputs. The flow checks the program bytes and
  compares retirement traces across variants. A single variant checks the
  reference and trace length only. `control/summary.json` contains step
  counts and redirect statistics.
* `<name>/synth/synth_stat.txt` reports mapped cell area in µm².
  `<name>/synth/NzeaCore.rpt` supplies the worst `core_clock` setup slack
  (`wns_ns`, also exposed as `slack_ns`), its estimated `fmax_mhz` and total
  negative setup slack across the clock group (`tns_ns`).
  Inspect the report separately for clock-gating and hold checks.
* `target_mhz` constrains ABC and STA. `estimated_us` divides the whole-program
  Verilator cycle count by the pre-layout setup frequency in MHz. This estimate
  assumes the control testbench's one-cycle memory. It does not establish a
  measured operating frequency or timing closure after routing.
* Power analysis is disabled. `power_mw` and skipped measurements are null.
