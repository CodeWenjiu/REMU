# UCAS computer-architecture lab reports

One PDF per lab. Sources and the generated PDF live in the matching `labN/`
folder:

- `lab1/` — 实践题目一 处理器核设计: register file, ALU and the single-cycle
  RV32I processor. Source `lab1.typ`.
- `lab2/` — 实践题目二 gem5. Source material is in `~/project/capd-lab/Gem5-lab/`.
- `lab3/` — 实践题目三 HLS GEMM + DistilBERT. Source `lab3.typ`; code in
  `~/project/capd-lab/acc/`.

`lab-report.typ` is the shared layout mirroring the course LaTeX template.
Waveform dumps are not copied into the repository: they stay under
`${CAPD_LAB:-$HOME/project/capd-lab}/fpga/sim_out`, and `just lab` creates the
git-ignored `reports/waves` symlink to that directory on first use.

`lab-report.typ` also defines `wave()`, which renders a waveform figure through
`wave.wasm`. The wasm is a Typst plugin built from `crates/pulse/plugin` on top
of `pulse_wave`'s plot renderer: Typst reads the VCD/FST bytes and hands them to
the plugin with a JSON spec, so rendering a figure runs no external tool. Each
lab declares its figures inline:

```typst
#wave(
  "waves/alu/dump.vcd",
  "alu_test",
  ("ALUop", "A", "B", "Result", "CarryOut", "Overflow"),
  at: "5330-5410",
  px: 6,
  caption: [ADD 组],
) <fig-alu-add>
```

Paths are relative to this directory (`lab-report.typ` contains the `read`).
Rebuild the plugin with `just wave-plugin` after changing `pulse_wave`, and
commit the refreshed `reports/wave.wasm`.

Build a report from the repository root (the `reports/waves` symlink must
exist; `just lab` creates it on first use):

```sh
nix develop --command bash -c 'typst compile --root doc/architecture/exp/reports doc/architecture/exp/reports/lab1/lab1.typ'
```

From `doc/architecture`, `just lab` builds `lab1` and opens it; pass `lab2` or
`lab3` to build those reports. The submitted copy is named `prjN.pdf` (`prj1.pdf`
for lab1, `prj3.pdf` for lab3) in the course repository's `reports/` directory.
