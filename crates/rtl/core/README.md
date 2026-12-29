# Rust core generation

`rtl_core` and `rtl_cli` generate RTL through the Rust DSL and CIRCT without the JVM. Targets cover standalone integer leaves, the configured integer path, the integrated processor core, simulated and hardware tiles, the split subject boundary, and `lxb_artix7` FPGA board logic. `just dump` invokes this generator with `--workspace-layout`; `just dump-rust` keeps output under the isolated `build/rust` tree.

## Layout

`rtl_core` owns the CPU pipeline (`front`, `middle`, `back`), decode, floating-point integration, and the standalone core boundary. The other designs are separate Cargo packages:

- [rtl_common](../common/src/) provides LiteBus, fabric, arithmetic and statistics. [rtl_platform](../platform/src/lib.rs) defines peripheral windows and timing constants. A standalone core uses its MMIO ranges without linking any device implementation.
- [rtl_tile](../tile/src/lib.rs) connects the core to [rtl_cache](../cache/src/) and [rtl_device](../device/src/). [rtl_sim](../sim/) owns simulation boundaries and DPI sources, and [rtl_fpga](../fpga/) owns board logic and tools.
- [rtl_cli](../cli/) dispatches `just dump`; [rtl_lab](../lab/) builds independently of the CPU and SoC.

- [src/fp/](src/fp/) contains the HardFloat assembly script and SystemVerilog wrappers. Pulse event files live beside the corresponding RTL modules. `middle/issue-legacy.pulse` targets pre-migration traces. [issue.pulse](src/middle/issue.pulse) uses the Rust design's channel metadata from the matching `trace.json` or elaborated circuit.
- [tests/](tests/) contains Rust integration tests, shared assembly programs under `asm/`, and testbenches grouped by module or workload.
- [../fpga/](../fpga/) contains the Vivado flow, xsim scenarios and vendor models. Run its recipes from the workspace root with `just fpga`.

## Generate

Run at the workspace root inside the development shell (`nix develop`):

```sh
just dump --target core --isa riscv32im
just dump-rust --target core --isa riscv32im
just dump-rust --target core --isa riscv32im --flow yosys --profile ppa --out-dir build/rust/riscv32im/core-hw
just dump-rust --target tile --isa riscv32im --tcm true --icache none --dcache none
just dump-rust --target int-path --isa riscv64i
just dump-rust --target fpga --isa riscv32imf --board lxb_artix7 --clock-mhz 100 --probes '*core*'
cargo run --locked --quiet -j 2 -p rtl_cli -- --target alu --isa riscv64i --alu fast --bytecode > build/alu64.mlirbc
```

`just dump` runs `cargo run --locked --quiet -j 2 -p rtl_cli -- --workspace-layout`, and `just dump-rust` runs the same command without `--workspace-layout`. The CLI default (and `just dump-rust`) places full designs under the isolated `build/rust/<isa>/<target>` tree described below. With `--workspace-layout` (`just dump`), non-fast-boot full designs and `subject` default to `build/<target>/<platform>/<isa>`, where `platform` is `--platform` (default `yosys`) or the board name for `fpga` (for example `build/core/yosys/riscv32im` or `build/fpga/lxb_artix7/riscv32im`); an explicit `--out-dir`/`--outDir` still wins. `just sta-rust [core|tile] [isa]` generates synthesis-shaped RTL with `just dump-rust --flow yosys` (defaults `core` and `riscv32i`) and runs the existing synthesis/STA scripts on `build/rust/<isa>/<target>`.

The same `--target` option selects either a design (`core`, `tile`, `subject`, `fpga`) or a standalone module (`alu`, `bru`, `sysu`, `int-path`). Both support RTL generation through CIRCT. Design targets handle integration, including simulation boundaries and companion files. Modules use the requested ISA and applicable integer unit options. They reject design-only flags such as `--platform`, `--default-pc`, `--clock-hz`, board and cache options, and `--flow verilator`.

| Target | Generates | Restrictions |
|---|---|---|
| `alu`, `bru`, `sysu` | Standalone integer leaves. | RV32/RV64. `--alu` is accepted only on `alu` (also `int-path` and processor targets); standalone targets default to the Carry ALU. |
| `int-path` | Standalone integer path with blocking M operations. The integrated core instead reserves completion queue entries for tagged MUL/DIV results. | Accepts `--alu`, `--pc-step` and, when M is enabled, `--mul`/`--div`; rejects processor-only policy flags (`--front`, `--bypass`, `--cq-depth`, `--bpu`, `--power`, `--csrPath`, `--mem`, `--fpu`, `--issue`) and profiles other than `baseline`. M adds MUL/DIV tags, C changes the fall-through step, F changes SYSU FP CSR behavior. |
| `core` | `NzeaCore` (or `SimCore` under the default Verilator flow) with fetch, decode, issue, execution, retirement and CSR/trap/IRQ handling. Simulation adds stats and DPI bridges. | RV32/RV64 profiles below. F profiles are RV32-only and require split output. Use `--bpu` to enable prediction with C. |
| `tile` | `NzeaTile` (or `SimTile` under the default Verilator flow) with fabric, platform devices, RAM/TCM and optional caches. | Hardware tile (`--flow yosys`) requires RV32 for UART; simulated tile accepts RV32/RV64. `--icache`, `--dcache`, `--tcm`, `--external-ram` only here. |
| `subject` | Split RV32I Verilator boundary with `IbusDpiDevice`, `BusDpiDevice`, `BenchTimer`, `Clint` and bus DPI sources. | RV32I only; rejects `--stdout`, `--bytecode` and `--flow yosys`. Default output for the CLI and `dump-rust` is `build/rust/subject-rtl`. |
| `fpga` | `BoardLogic` for `lxb_artix7` with DDR3 path, boot clocking, pads, probes and companion artifacts. | RV32 only. Board clock is `--clock-hz` or `--clock-mhz` (default 100 MHz, 10-800 MHz in whole kHz). `--board` only accepts `lxb_artix7`; `--fast-boot` and `--probes` only here. Board programming and ILA capture are outside this document. |

Output behavior:

- Leaves and `int-path` print SystemVerilog to stdout by default. `--stdout` prints one SystemVerilog file without sidecar artifacts; `--bytecode` writes binary MLIR to stdout and bypasses firtool; `--keep-ports` retains internal ports by disabling firtool optimization. `--out-dir` uses firtool split output; resolve `filelist.f` relative to that directory and keep separate directories per target and ISA.
- Without `--workspace-layout`, full designs default to `build/rust/<isa>/<target>` (`-sim` for the default simulated core/tile, `-fast-boot` for fast-boot FPGA); `--workspace-layout` changes the default to `build/<target>/<platform>/<isa>` as described above. They write `filelist.f` and `resolved-config.json`. All split RTL outputs also include [Pulse metadata](../../nzea/dsl/README.md#waveform-metadata) in `trace.json`. Simulated core/tile also emit DPI wrappers/sources and `.stats.toml` counter schema plus stat boxes; synthesis-shaped `--flow yosys` output omits DPI and stat artifacts.
- `--flow` defaults to `verilator` for `core`/`tile` without `--external-ram`, and to `yosys` for hardware and leaves. `--flow verilator` is valid only for simulation-capable core/tile (without `--external-ram`) or the subject boundary.
- `--external-ram` on a tile exposes a 512 MiB RAM window instead of the default 128 KiB local RAM and is not simulation-shaped.
- `--fast-boot` conflicts with `--out-dir`; F full designs and FPGA require directory output (default or explicit) for companion files, so `--stdout`/`--bytecode` are rejected there. `--stdout` conflicts with `--out-dir` and `--bytecode`; `--bytecode` conflicts with `--out-dir` and `--keep-ports`. `--board`, `--probes` and `--clock-mhz` require `fpga`.

## Core configuration

`CoreConfig` carries an `Isa`, a `CorePolicy` and an explicit reset PC. The ISA controls instruction semantics. The policy groups fetch and prediction in `frontend`, bypass and completion in `backend`, store buffering and load formatting in `memory`, and PC stepping, arithmetic units, operand isolation and FPU timing in `implementation`. Each group validates its own constraints. The CLI and the generators share these checks.

```rust
use rtl_core::{CoreConfig, CorePolicy, InstructionBuffer, Isa};

fn example() -> Result<CoreConfig, String> {
    let isa: Isa = "riscv32imc".parse()?;
    let mut policy = CorePolicy::BASELINE;
    policy.frontend.buffer = InstructionBuffer::FallThrough(2);
    policy.backend.cq_depth = 2;
    let core = CoreConfig { isa, policy, reset_pc: 0x8000_0000 };
    core.validate()?;
    Ok(core)
}
```

- Start with `riscv32i` or `riscv64i` and append optional extensions in the order `m`, `f`, `c`. M adds multiply and divide. F adds single-precision floating point on RV32, independently of M, including `riscv32if` and `riscv32ifc`. C enables compressed instructions. Duplicate and out-of-order extensions are rejected.
- Default reset PC is `0x80000000`; it must fit XLEN and be 4-byte aligned, or 2-byte aligned when C is enabled.
- The Rust API uses `policy.frontend.bpu` directly for both instruction alignments. The example above keeps the baseline predictor. Set the field to `None` for sequential fetch.
- With C, CLI presets select sequential fetch unless you set `--bpu` explicitly. For example, `--isa riscv32imc --bpu gshare:64:8:8+history:spec --front flow2` selects speculative GShare with a two-entry fall-through buffer. Bimodal and inline TAGE work with C as well.
- Full-design F profiles invoke `crates/rtl/core/src/fp/hardfloat.nu` to produce `FpIssue.sv`; this needs `nu`, `iverilog` and `unzip` and downloads HardFloat into `build/fp32` on first use.
- Clock defaults to 50 MHz for non-FPGA targets. Tiles (simulated or hardware), simulated core and subject require at least 10 MHz (the CLINT rate).

Execution policy flags:

- `--alu compact|carry|fast`, `--mul balanced|deep-pipe|dsp|iterative`, `--div restoring1b|early-out|radix4`, `--bypass execute|commit|none`, `--cq-depth 0|2|4|8`, `--bpu off|bimodal:P:B|gshare:P:B:H|tage:P:B:C:U:N/H/T[,N/H/T...][+option:value]*`.
- `--pc-step prefix|native` selects how fetch and integer execution calculate sequential addresses, independently of the ALU. The prefix implementation increments the word index in parallel with the halfword decision. Native uses a width-limited addition. Core and tile presets select prefix. FPGA and standalone `int-path` default to native. An explicit flag takes precedence. The setting only covers sequential steps. Branch targets, trap vectors and division sign correction have their own arithmetic.
- `--bypass execute` forwards the youngest matching integer result from the execution slot or the CQ. An unfinished younger write blocks an older result to the same register. `commit` waits for all matching producers to retire and permits same-cycle writeback forwarding. `none` also waits through writeback. The latter two omit the early data selectors and CQ register ownership tracking.
- `--cq-depth` sizes the general completion queue (CQ). The old `--lsq-depth` and `--lsqDepth` spellings remain aliases. The LSU tracks load tags separately. Use zero for blocking operation or a power of two of at least two. With F, the five-bit outstanding count includes the execute slot, so the largest supported power-of-two CQ depth is 16.
- `--mem sb<N>:<lsu|cq>` sets store buffer depth and the location of load formatting metadata. A nonzero depth must be a power of two of at least two and requires a CQ. With CQ metadata, all entries share a load formatter selected by the unique outstanding response tag. Blocking loads always use the LSU.
- `--profile baseline|area|ppa|freq|ipc` selects a processor preset. `--power none|isolate` controls operand isolation and accepts `off`/`false` or `on`/`true`. `--csrPath per-entry|sideband` (alias `--csr-path`) selects how queued CSR state is stored. `--fpu serial|pipelined` selects FPU timing. `--issue single` selects the only supported issue width.
- Profile presets, before explicit policy flags override individual fields (`resolved-config.json` records the requested profile name):

| Profile | ALU / MUL / DIV | Bypass / CQ / front | BPU | Power / mem / CSR / FPU |
|---|---|---|---|---|
| `baseline` | Compact / Balanced / Restoring1b | Execute / 4 / coupled | `bimodal:64:4` | isolate / `sb0:lsu` / sideband / serial |
| `area` | Compact / Iterative / Restoring1b | Commit / 0 / coupled | off | isolate / `sb0:lsu` / sideband / serial |
| `ppa` | Compact / Balanced / EarlyOut | Execute / 4 / coupled | `bimodal:64:8+ras:2+btb:regs+returns:4+targets:conditional+predecode:pair` | isolate / `sb2:lsu` / sideband / pipelined |
| `freq` | Fast / DeepPipe / EarlyOut | Execute / 4 / coupled | `bimodal:64:4` | none / `sb2:lsu` / sideband / pipelined |
| `ipc` | Fast / Balanced / Radix4 | Execute / 8 / ibuf8 | `tage:64:32:3:2:16/4/6,16/8/7,16/16/8,16/32/9+ras:2+returns:4+targets:conditional+ways:4+fill:pipe+restart:early+read:ahead+lookup:staged+train:pipe+history:spec+index:xor+predecode:both` | isolate / `sb4:lsu` / sideband / pipelined |

`--profile` values other than `baseline` require a processor target (`core`/`tile`/`fpga`); `--profile baseline` is accepted elsewhere but has no effect.

- `--front coupled` (alias `ibuf0`) connects fetch directly to decode. `ibuf<N>` registers every instruction. `flow<N>` forwards an instruction through an empty buffer and stores it if decode stalls. Both buffers accept powers of two of at least two, work with or without C and discard queued instructions on a redirect. A full buffer keeps input ready low through the first pop. This breaks the combinational ready path. The fall-through option retains a combinational data path when empty.
- `--profile` (other than `baseline`), `--bypass`, `--cq-depth`, `--front`, `--bpu`, `--power`, `--csrPath`, `--mem`, `--fpu` and `--issue` require a processor target (`core`/`tile`/`fpga`). `--mul` and `--div` require M and `core`/`tile`/`fpga`/`int-path`. BPU entries and targets are powers of two from 2 to 4096.
- `P` and `B` size the base counter table and the target table. GShare XORs a folded `H`-bit history with the halfword index for C or the word index otherwise. TAGE accepts one to eight `N/H/T` banks (entries/history/tag bits) in strictly increasing history order. History lengths are 1–256, tags 2–30 bits, counters `C` 2–8 bits and usefulness `U` 1–8 bits.
- `+history:resolved|spec` selects registered outcomes or speculative history rebuilt from EX and younger branches (`spec` requires a history predictor). `+snapshots:depth` sets the power-of-two fetch evidence queue depth (default 8) and requires a history predictor. TAGE also accepts `+train:direct|pipe` and `+lookup:inline|staged` (both require TAGE). Staged lookup predicts with the base table first and corrects at the instruction response. `+restart:early` requires staged lookup or jump predecode.
- `+targets:shared|split|conditional` selects whether jumps share direction training, bypass it or stay out of the BTB. History predictors require split (their default) or conditional. `+target:page` stores compact conditional targets only. `+index:low|xor`, `+read:next|ahead`, `+ways:count`, `+fill:direct|pipe`, `+protect:budget`, `+pht:regs|ram` and `+btb:regs|ram` configure table access. Pipelined fill requires multiple ways; multiway BTBs require zero protection; a BTB needs at least two sets (`ways <= targets/2`).
- Return and jump modifiers: `+ras:depth` (1–4096), `+returns:btb` or `+returns:entries` (requires RAS), `+predecode:off|jal|pair|both`. When a RAS is enabled, BTBs with at most four entries default to a separate return tag table of the same size; larger ones store the return bit in the BTB. Conditional targets with a RAS require a separate return tag table (not `returns:btb`). Example: `--bpu bimodal:64:4+ras:2+predecode:both+btb:regs`.
- Core/tile defaults are `CorePolicy::BASELINE` (compact ALU, balanced MUL, restoring1b DIV, execute bypass, CQ depth 4, coupled frontend, bimodal 64 entries/4 targets, operand isolation, `sb0:lsu`, sideband CSR path, serial FPU, single issue). FPGA targets force the Carry ALU, use DSP MUL for balanced M MUL, set register BTBs for BPUs with at most four targets, and move LSU format metadata to the completion queue when CQ depth is nonzero and the store buffer depth is zero. Standalone targets default to the Carry ALU.

The CLI starts with the selected preset, applies explicit policy flags and selects sequential fetch for C if `--bpu` was omitted. FPGA mapping runs last via `for_fpga()`. In Rust, `CorePolicy::FPGA` retains the arithmetic preset alone. Use `policy.for_fpga()` to apply the board's storage choices as well. Check the resulting `resolved-config.json` in each split design directory.

| Field | Meaning |
|---|---|
| `requested.profile`, `requested.overrides` | Selected preset and the explicit policy options supplied by the caller. |
| `effective` | Active hardware settings, including normalized BPU options and `cqDepth`. Disabled units have null values, including MUL/DIV without M, FPU without F and the queued CSR path without a CQ. |
| `adjustments` | Reasons for ISA or target changes, including explicit choices with no active hardware. |

Legacy top-level fields such as `lsqDepth` and the selected `fpu` mode remain available for existing consumers. Use `effective` to compare generated hardware.

### Mixed-width fetch

With C enabled, [the aligner](src/front/fetch/mixed.rs) forwards a complete instruction from the response the cycle it arrives. It keeps one upper halfword. That halfword can hold a complete compressed instruction or the beginning of a 32-bit instruction. A redirect to an upper halfword discards the lower half of the first response. The bus still fetches aligned words. The optional instruction buffer sits after alignment and expansion.

Each predictor lookup uses the next instruction PC. Tags, targets, history indices and return links retain bit 1. A stall holds the target, counter and training evidence until the instruction is accepted. A predicted transfer restarts the request stream and drops the saved halfword while preserving older buffered instructions. An execution or trap redirect takes priority and flushes the instruction buffer. A stale target cannot redirect a non-control instruction.

C supports both registered and early jump predecode. The staged TAGE provider and the `+snapshots` request queue depend on a one-to-one mapping between requests and instructions. The CLI rejects `+lookup:staged` and explicit `+snapshots` with C. Rust validation rejects staged lookup. The `snapshots` field sizes the request queue only on the fixed-width path.

### Tile cache options

- Both caches accept `none`, `baseline` (the default), or `setsxwaysxlineBytes:plru|random|nmru:registers`. The baseline has 64 sets, 4 ways, 16-byte lines and PLRU replacement.
- `--icache` accepts reads only. The legacy suffixes `:wt` and `:write-through` have no effect. `--dcache` accepts reads and writes, using write-through by default. Append `:wt` or `:wb` to a custom DCache configuration, or use `--dcache write-back` for the baseline geometry with write-back.
- In `resolved-config.json`, each enabled cache reports `access` as `ReadOnly` or `ReadWrite`. The `writePolicy` field is `null` for read-only access and `WriteThrough` or `WriteBack` for read-write access. A disabled cache is `null`.
- Sets and ways must be powers of two >= 2. Lines are powers of two >= 4 and a multiple of the bus word. The CLI limits generation to 1024 sets, 64 ways, 1024 line bytes and 1 MiB total per cache. See [RTL configuration validation](../README.md) for how hardware constraints and CLI limits are enforced. Macro storage choices are not supported.

`rtl_core` depends on the Rust DSL (`nzea`), not on `rtl_cli` or the test harness. Units implement `Generator`; standalone leaves and `int-path` share bundle declarations with the integrated core. For non-M profiles the integer path has two tag bits selecting ALU, BRU or SYSU above a 10-bit RV32 or 15-bit RV64 payload; the fourth encoding does not complete. M profiles add MUL and DIV tags. A branch redirects only on a valid first cycle, and the predictor update is registered one clock later.

## Verify

```sh
just test-rust
```

This runs the native packages together. Use `just test rtl_cache`, `just test rtl_device`, or `just test rtl_core` to test one package in isolation. Ordinary tests lower native bytecode and simulate with Icarus Verilog and Verilator, covering ISA semantics (RV32/RV64, M/C/F), execution policies, profile and policy resolution, caches, tile devices, DPI harnesses, stats, fabric, FPGA clock/XDC/ILA logic and CLI generation checks. They require `firtool`, `iverilog`/`vvp`, `verilator`, `yosys` and `nu` for HardFloat assembly (HardFloat sources are cached in `build/fp32`, downloading on first use). Additional Rust checks are `just test-rust-control` (RV32IM/RV32IMF control program values and retirement records in `build/rust/control`), `just test-rust-issue-events` (Pulse events against counters), and `just test-rust-tile` (TCM, arm I/O and FP retirement with `--irq-at-fdiv`). `just test` runs the full Rust suite with no argument, or `just test <module>` runs `cargo test --locked -j 2 -p <module> -- --test-threads=2`; `just test-match <module> <pattern>` filters tests in a package by name.

`just test-match rtl_core issue_events` elaborates `Middle` in isolation. The [issue test](tests/issue/main.rs) checks the hardware counters and the exact Pulse event cycles across all 16 input combinations. `just test-issue-events` and `just test-rust-issue-events` run the same assertions on `Middle` from a full core dump. Both paths use Pulse in process.

`just lab` dispatches to `rtl_lab` (`cargo run --locked --quiet -j 2 -p rtl_lab --`): `just lab list`, `just lab describe <name> [--param value ...]`, `just lab gen <name> [--out <dir>] [--param value ...]`, and `just lab export <name> [--dest <dir>] [--param value ...]` expose the course generators (`alu`, `reg_file`, `shifter`, `simple_cpu`). `describe` prints parameters, and ports once all required parameters are given; `gen` and `export` default to `build/lab/<name>`, and `export` writes `.v` copies. Parameters use `--name value` pairs.

`just test-control` writes traces to `build/control`. `CONTROL_RAS=1` expands the run to eight configurations; adding `CONTROL_DIRECTION=1` runs all 52. Use `CONTROL_PROFILES=gshare,staged,apage just test-control` to select a subset, or set `CONTROL_FRONT` to a registered or fall-through buffer. Select `imc` explicitly to exercise mixed-width fetch. To compare against a previous run without overwriting it, use `nu -n crates/rtl/core/tests/control/check.nu --rust --reference build/control` with the same settings. This writes `build/rust/control` and byte-compares `step.hex`, `outputs.txt`, `commit.txt` and cycle-stamped `execute.txt`.

```sh
CONTROL_PROFILES=imc CONTROL_FRONT=flow2 just test-control
just compare-core --isa riscv32imc --profiles baseline,cq2,cq2+ibuf2,ibuf2 --clk-mhz 1000
just compare-core --isa riscv32imc --profiles baseline,bimodal,calls,calls-early --clk-mhz 1000
just compare-core --isa riscv32imc --profiles baseline,gshare,tage,gshare+flow2,tage+ibuf2 --skip-sta
```

`just test-match rtl_core prefix_and_native_steps` uses Yosys SAT to prove both sequential PC implementations equivalent for all XLEN-bit PCs and both instruction lengths. `just test-match rtl_core youngest_writer_wins` checks competing integer writers under all bypass policies on RV32 and RV64 at CQ depths two and four.

The [Core comparison guide](../../../synth/README.md) describes the firmware checks, synthesis reports and limits of the timing estimates.

Use `CONTROL_PRESET=ipc just test-control` to compare a complete core preset (`baseline`, `area`, `ppa`, `freq`, `ipc`) on RV32IM and RV32IMF. Each preset has its own `preset-<name>` subdirectory. Do not combine this with frontend overrides: the preset supplies its own buffer and predictor.

For optional Carry equivalence checks, set `NZEA_CARRY_REFERENCE` to an absolute path containing independent `rv32i-carry/` and `rv64i-carry/` RTL snapshots, each with `Alu.sv`, `Bru.sv`, `Sysu.sv` and `IntPath.sv`. The [test harness](tests/common/mod.rs) renames legacy top-level ports in the flattened reference before building the miter. The snapshot files stay unchanged.

```sh
cargo test --offline --locked -p rtl_core equivalent_to_reference_carry -- --ignored
```

These ignored tests compare the standalone `Alu`, `Bru`, `Sysu` leaves and `IntPath` only; they do not cover the integrated core, tile or FPGA. Each leaf is compared combinationally for arbitrary inputs. The path check flattens the two hierarchies independently and uses temporal induction with zero initial state on both sides. That is a proof assumption, not an initialization guarantee for unreset payload registers. The directed simulation also exercises active-low reset, held issues, JALR overflow, CSR forwarding and FENCE stalls. Neither check establishes timing or equivalence of a full CPU.
