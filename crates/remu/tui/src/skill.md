---
name: remu
description: Use this skill when you need to invoke remu for difftest debugging, run embedded apps, or understand remu CLI usage. Covers batch mode, watchdog, sim-options, and interactive commands.
---

# remu

Run commands at the root of the single remu workspace. Enter `nix develop` for RTL generation, cosim and software simulation. `nix develop .#software` also supports software-only work without CIRCT.

## Part 1 — remu Project

### AI Agent Rules (MUST FOLLOW)

When working with remu as an AI agent, **always** apply these rules:

1. **Always use `--batch`** — without it, remu enters the interactive TUI and
   will block forever waiting for stdin. Never invoke remu without `--batch`.

2. **Always enable the watchdog** — add `sim-opt=watchdog=5` to the cosim
   node, e.g. `--node 'elf=app.elf,platform=cosim,sim-opt=watchdog=5'`. Without
   it, a deadlocked program will hang indefinitely.
   Format: `MxN` where M = consecutive misses (default 3), N = check interval in seconds.
   The watchdog is fed by *commits*: it trips when the core retires no instruction
   for `M × N` seconds. Use `watchdog=10` for programs whose steps are expected to
   take long (e.g. a slow access) between commits.

3. **Check the exit code**. Plain batch scripts can succeed after a breakpoint or
   a finite step command. For regression runs, use a budget or a run report to
   require a successful program exit on every node.

4. **Distinguish the two batch entry points.** `just run-app ... --batch` adds `--startup continue all`. When invoking `remu_tui` directly, request `--batch --startup continue all` or provide explicit stepping commands.

5. **Always enable difftest for RTL verification** — put `difftest=remu` in
   the cosim node's key list (`--node 'elf=app.elf,platform=cosim,difftest=remu'`).
   The RTL model is only verified against
   remu's reference model via difftest; without it, a silently wrong DUT can
   produce `GOOD EXIT` and mask real bugs. Omit only when: (a) probing
   non-deterministic behavior impossible to compare, or (b) performance
   benchmarking where diff overhead matters.

### Bounded batch runs

```nu
just run-app hello_world target=riscv32im backend=cosim difftest=remu sim-opt=watchdog=3x5 --batch -- --max-commits 100000 --progress-ms 1000 --run-report target/run.json
```

Use any combination of `--max-commits`, `--max-cycles` (cosim only) and
`--max-wall-ms`. Each node accumulates its own budget over startup commands.
Simulation time excludes setup. Limits and progress are checked between steps,
so a slow step may cross a cycle or time limit. Keep the watchdog enabled.
Progress goes to stderr as JSON. Unavailable metrics are null.

`--run-report PATH` writes `remu-run/1` after execution, including failed runs. For a cosim difftest, verify `complete`, per-node `reason` of `success`, positive `compared_commits` and a null `mismatch`. Count `mmio_syncs` separately.
It includes per-node stop reasons, counts, comparison and MMIO sync coverage,
the last 64 committed PCs with sequence and cycle, register differences on
failure, and platform statistics when available. Use an existing parent directory.
Any of these options enables strict completion checks. Plain batch mode keeps
its debugging behavior.

### Failure artifacts and reset replay

Batch cosim difftest saves failures under `target/runs/<id>/`. Use `--artifacts DIR`
for a fresh directory on every outcome and `--history N` to change the default
64 retirements. The manifest indexes statistics, commit history and the first
mismatch. A replay of a failure returns failure too. Check `replay_match`.

For a single core or tile running under `cosim` with an ELF and `--startup continue` or
`continue all`, repeat the original command with the same executable, node,
inputs and model, adding `--replay DIR/manifest.json --artifacts NEW_DIR`.
Optionally add `--wave-window 100..200` for inclusive cycles after reset.
Use `just pulse-run NEW_DIR 114` to sample the clock immediately before the rising
edge of retirement 114. The number is the one-based commit sequence in the run.
Choose one from `nodes[0].wave.samples` in `manifest.json`, whose columns are
commit, cycle and sample. The command also accepts the manifest path.

```nu
just pulse-run NEW_DIR 114 --scope '*debugger' --signals trace.valid,trace.bits.rd_index,trace.bits.rd_value --json
```

The run includes `window.fst` and, when available, the model's `trace.json` for
logical signal names. Use `just pulse --wave NEW_DIR/window.fst signal --scope '*debugger'`
to list physical names. These work even without trace metadata.

Replay supplies DPI device read data and verifies RTL interrupt transitions,
retirement digests every 256 commits and the stop boundary. Check `replayable`.
A truncated log, concurrent nodes, other startup scripts, host side effects
and inputs outside DPI are outside the replay guarantee.

### Platforms

remu supports multiple execution platforms for embedded apps:

| Platform | Description |
|----------|-------------|
| `remu` | Built-in RISC-V simulator (default) |
| `qemu` | QEMU system emulation (riscv32 virt machine) |
| `spike` | Spike RISC-V ISA simulator |
| `host` | Native execution on the host CPU |
| `rcore` | User application on the rcore kernel and firmware |

### just Recipes

#### `run-app APP…`

Build and run one CPU per bare `APP` token. Following `KEY=VALUE` tokens
configure that CPU, so each setting can live on its own line. For example,
`microbench` selects the `app_microbench` package in `crates/app/bins/microbench`.

```nu
# One CPU with defaults:
just run-app hello_world --batch

# Two CPUs, one app each:
just run-app hello_world timer --batch

# One CPU, one setting per line:
just run-app ...[
  microbench
    target=riscv32im
    backend=cosim
    difftest=remu
    app-args=test
    sim-opt=watchdog=3x5
  --batch
]

# Two CPUs with different configs:
just run-app ...[
  microbench target=riscv32im difftest=remu
  hello_world target=riscv32im backend=cosim difftest=remu sim-opt=watchdog=10
  --batch
]

# Cross-node mailbox (RX is interrupt-driven):
just run-app comm_test app-args=mailbox:tx comm_test app-args=mailbox:rx --batch

# Cross-node I2C (shared register target):
just run-app comm_test app-args=i2c:tx comm_test app-args=i2c:rx --batch

# Full software difftest:
just run-app microbench target=riscv32im difftest=remu app-args=ref --batch

# Host-native run:
just run-app microbench target=riscv32im app-args=ref --platform host

# QEMU:
just run-app microbench target=riscv32im --platform qemu

# Spike:
just run-app microbench target=riscv32im --platform spike
```

| Arg | Default | Description |
|-----|---------|-------------|
| `APP…` | required | One CPU per bare token; following `KEY=VALUE` tokens configure it |
| `--platform` | `remu` | Runtime: remu, qemu, spike, host, rcore (qemu/spike/host/rcore take exactly one app) |
| `--dev` | false | Debug build of the host `remu_tui` |
| `--batch` | false | Non-interactive: `--batch --startup continue all` |
| `-- REMU_ARGS…` | — | Extra flags forwarded to `remu_tui` (e.g. `--startup`, another `--node`) |

Per-CPU keys (`KEY=VALUE`, bound to the nearest preceding `APP`):

| Key | Value |
|-----|-------|
| `target` | Build target/ISA shorthand (default `riscv32i`) |
| `backend` | `remu`, `spike`, `cosim` (default `remu`) |
| `difftest` | `remu`, `spike`, or `none` |
| `app-args` | Build-time arguments embedded in this app |
| `sim-opt` | `KEY=VALUE`; repeatable |

The number of CPUs is the number of bare `APP` tokens. An app-less CPU is only
available through the `-- --node` passthrough.

> Nushell: spread a list with `...[...]` for multiline invocations. Quote tokens containing commas or spaces.

#### `build-app APP [target]`

Build an embedded app without running it.

```nu
just build-app hello_world riscv32im
just build-app microbench riscv32im
```

#### `clean-app`

Remove app build artifacts under `target/app`, `target/app_zve32x` and `target/app_rv32imf`.

```nu
just clean-app
```

***

## Part 2 — remu_tui

remu_tui is the command-line interface to the remu simulator/debugger.

### Quick Invocation

```nu
# Via just (recommended):
just run-app hello_world target=riscv32im difftest=remu --batch

# Via cargo directly:
cargo run -p remu_tui --release -- ...[
  --node 'elf=path/to/app.elf,isa=riscv32im,platform=cosim,difftest=remu,sim-opt=watchdog=5'
  --batch --startup '{' continue '}'
]

# Per-node ISA and device config:
cargo run -p remu_tui --release -- ...[
  --node 'elf=tx.elf,isa=riscv32i,dev-addon=configs/devices/mailbox.conf'
  --node 'elf=rx.elf,isa=riscv32im,difftest=remu'
  --batch --startup '{' continue all '}'
]
```

### CLI Options

| Option | Default | Description |
|--------|---------|-------------|
| `--node KEY=VALUE,…` | required | One processor per occurrence; comma-separated keys configure that node only. A bare `--node` starts a CPU with no image |
| `--batch` | false | Batch mode: run `--startup` then `quit`, no implicit `continue` |
| `--startup TOKENS...` | empty | Commands to run at startup |
| `--skill` | false | Print this document and exit |

Per-node `--node` keys (comma-separated; unset keys keep `CpuOption::default()`):

| Key | Value |
|-----|-------|
| `elf` | Program image path; empty clears it |
| `isa` | ISA spec for this node |
| `platform` | `remu`, `spike`, `cosim` |
| `difftest` | `remu`, `spike`, or `none` to clear |
| `init-pc` | Reset PC |
| `firmware`, `app`, `app-args` | Override those bus images/arguments |
| `mem-base`, `dev-base`, `mem-addon`, `dev-addon`, `mem`, `dev` | Override the node's memory/device config |
| `sim-opt` | Backend-specific `KEY=VALUE` for this node |

### Per-node Backend Options (`sim-opt=`)

Pass KEY=VALUE pairs inside a node spec. Repeat `sim-opt=` for multiple pairs.
Scoping is determined by that node's `platform`.

#### cosim

The cosim backend uses this workspace's `rtl_cli` in `crates/rtl/cli`, which elaborates RTL written with the nzea DSL in `crates/nzea/dsl`. Verilator compiles the generated RTL and the backend loads the model on demand.
Under `target/remu-so/cosim/<target>/<isa>/`, generated files live in `rtl/<input-id>/verilog/` and libraries in `native/<build-id>/libcosim.so`. The log reports `generation=hit` for the generator and `cache=hit` for the library.

| Key | Values | Example |
|-----|--------|---------|
| `target` | `core` (default), `tile`, or a design declared in `subjects/<name>/subject.toml` | `sim-opt=target=tile` |
| `watchdog` | `5`, `3x10`, `3x0.5`, `test`, `off` | `sim-opt=watchdog=3x10` |
| `action` | `run` (default) or `flash` to deploy one ELF to a connected board with `probe` | `sim-opt=action=run` |

Use at most one cosim processor per process. Core and tile share their design options with `rtl_cli`. For example, `sim-opt=cq-depth=2` and `sim-opt=bpu=off` select a model. Comma-separated lists can be passed directly. Quote a value as a JSON string when it embeds another assignment, as in `--node 'app-args="x=1,y=2",isa=riscv32im'`. The launcher owns ISA, flow and output directory. Set the reset PC with `init-pc` on the node. A loaded firmware ELF takes precedence. External subjects require their declared entry address and may lack a retirement stream.

```nu
--node 'elf=app.elf,platform=cosim,sim-opt=target=core,sim-opt=watchdog=5'
```

> **RTL (cosim) runs: benchmark sizing & watchdog**
>
> The cosim backend is ~40-50x slower than the built-in simulators. For
> `microbench` (or any sized app) use the smallest tier on RTL —
> `app-args=test` (~10 s) — and keep `train` / `ref` / `huge` for the
> software platforms (`remu` / `qemu` / `spike` / `host`): `ref` takes
> about an hour on RTL.
>
> The watchdog trips when the core commits nothing for `misses × interval`
> (it is fed per committed instruction, not per cycle), and it is what turns a
> deadlocked DUT into a diagnosable failure: it prints the last commit cycle and
> the run fails as `stalled: no architectural progress` instead of `interrupted`
> (Ctrl+C). If a legitimate workload can go that long without committing —
> e.g. a memory access that takes ages — raise `misses`/`interval`
> (`sim-opt=watchdog=3x30`) rather than disabling it.

### Automation

For the commands below, use `target/release/remu_tui` from `cargo build --locked --release -p remu_tui`.

```nu
let node = 'elf=app.elf,isa=riscv32im,platform=cosim,difftest=remu,sim-opt=watchdog=5'
# Run to completion (drive program with explicit `continue`):
^target/release/remu_tui --node $node --batch --startup '{' continue '}'

# Step N then stop and dump register before quit:
^target/release/remu_tui --node $node --batch --startup '{' step 10000 '}' and '{' state reg gpr read x10 '}'

# Warm up, enable waveform, run to completion, print statistics:
^target/release/remu_tui --node $node --batch --startup ...[
  '{' step 10000 '}' and '{' func trace wave-form on '}' and '{' continue '}' and '{' stat print '}'
]

# Watchdog with custom misses × interval (2 × 0.5s = 1s timeout):
^target/release/remu_tui --node 'elf=app.elf,isa=riscv32im,platform=cosim,difftest=remu,sim-opt=watchdog=2x0.5' --batch --startup '{' continue '}'

# Two processors: run both, then focus the second node:
^target/release/remu_tui --node 'elf=a.elf' --node 'elf=b.elf' --batch --startup '{' continue all '}' and '{' select 1 '}'
```

### Interactive Commands

| Command | Description |
|---------|-------------|
| `continue [focus\|all]` | Run the focused processor, or every processor until all halt/exit |
| `stop` | Stop every processor at its next instruction boundary |
| `select N` | Target node N for subsequent commands (each TUI pane keeps its own output) |
| `step [N]` | Step N instructions (default 1) |
| `state reg gpr read X` | Read GPR register X |
| `state reg pc write ADDR` | Set PC |
| `state reg csr ...` | Read/write CSRs |
| `state bus ...` | Memory read/write operations |
| `func trace instruction on/off` | Toggle instruction tracing |
| `func trace wave-form on/off` | Toggle waveform tracing |
| `stat [print\|raw\|<name\|region>]` | Print statistics: everything (`print`, default), raw counters only (`raw`), or one counter/derived entry (its dependency counters included) or a region, by name |
| `stat json <PATH> [print\|raw\|<name\|region>]` | Write the same selection to a versioned JSON file instead of printing a table |
| `breakpoint set ADDR` | Set breakpoint |
| `breakpoint del ADDR` | Delete breakpoint |
| `quit` | Exit |

`and` and `or` are equivalent sequential separators, not shell-style conditionals. A command error aborts the chain. In the TUI, `step` and `continue` wait for their target before the next command; `continue all` waits for all nodes. A breakpoint, interruption or bad exit cancels the pending chain. Submit `stop` or `quit` separately to interrupt a run immediately.

A separator is **required** between blocks. Wrap each command in `{ }` to avoid ambiguity:

```
{ step 10 } and { state reg gpr read x5 }
{ state reg pc write 0x80000000 } and { continue }
```

Note: `stat` is platform-declared — cosim reads the RTL's stats schema
(`<Design>.stats.toml`, emitted next to `filelist.f`) for the counters, the
regions, the derived expressions and their formatting; remu hardcodes nothing.
An unknown name fails with the available names/regions; a build without a
schema fails with a clear error (no fallback numbers); an unavailable derived
value prints `n/a (reason)` instead of a fabricated number.

### Exit Codes

- `GOOD EXIT` / `BAD EXIT`: printed at the interactive prompt when the program
  terminates (finisher code 0x5555 vs anything else). `--batch` prints neither and
  signals through the process status instead
- Error output: difftest mismatches, state access errors, deadlock detection
- exit code 0: success; non-zero: failure (check stderr for details) —
  `startup failed` for a failing startup command, `program exited with failure`
  for a program that reported `BAD EXIT`
