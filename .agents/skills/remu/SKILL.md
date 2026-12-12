---
name: remu
description: Use this skill when you need to invoke remu for difftest debugging, run embedded apps, or understand remu CLI usage. Covers batch mode, watchdog, sim-options, interactive commands, and multi-node runs.
---

# remu

remu is a RISC-V simulator and difftest debugger.
Use this skill whenever you need to invoke remu for difftest debugging, run embedded apps, or understand remu CLI usage.

## Part 1 — remu Project

### AI Agent Rules (MUST FOLLOW)

When working with remu as an AI agent, **always** apply these rules:

1. **Always use `--batch`** — without it, remu enters an interactive REPL and
   will block forever waiting for stdin. Never invoke remu without `--batch`.

2. **Always enable the watchdog** — append `--sim-opt watchdog=5` when
   using nzea backend. Without it, a deadlocked program will hang indefinitely.
   Format: `MxN` where M = consecutive misses (default 3), N = check interval in seconds.
   The watchdog is fed by *commits*: it trips when the core retires no instruction
   for `M × N` seconds, prints the last commit cycle, and the run fails as
   `stalled: no architectural progress` (not the Ctrl+C `interrupted`). It only
   exists once the simulation runs, so it covers neither the dump/Verilator build
   that precedes a run nor anything the backend does before the first commit.
   Use `watchdog=10` for programs whose steps are expected to take long (e.g. a
   slow access) between commits.

3. **Check the exit code** — in `--batch` mode the process status is the signal:
   0 means the run finished, non-zero means failure (a startup command failed, or
   the program reported a failing exit); the reason is on stderr. At the
   interactive prompt the same outcomes print as `GOOD EXIT` / `BAD EXIT`.
   With several nodes the outcomes merge: a bad exit on any node fails the run,
   a good exit outranks a halt.

4. **`--batch` runs `--startup` then `quit`s, no implicit `continue`** — the
   startup script must end with `continue` or `step N` to drive program
   execution; otherwise the program simply won't run (no error). With several
   `--node`s, plain `continue` runs only the focused node — use `continue all`
   to run every node (`run-app --batch` does exactly that).

5. **Always enable difftest for RTL verification** — append `--difftest remu`
   when `--platform nzea` is used. The DUT (nzea RTL) is only verified against
   remu's reference model via difftest; without it, a silently wrong DUT can
   produce `GOOD EXIT` and mask real bugs. Omit only when: (a) probing
   non-deterministic behavior impossible to compare, or (b) performance
   benchmarking where diff overhead matters.

6. **Multi-node runs use the built-in `remu` backend** — one `--node` per
   processor. `--platform nzea` rejects more than one node because its DPI
   context is process-global, and `--sim-opt action=flash` needs exactly one
   `--node ELF`.

### Platforms

remu supports multiple execution platforms for embedded apps:

| Platform | Description |
|----------|-------------|
| `remu` | Built-in RISC-V simulator (default) |
| `qemu` | QEMU system emulation (riscv32 virt machine) |
| `spike` | Spike RISC-V ISA simulator |
| `host` | Native x86_64 (run the app directly on host CPU) |

### just Recipes

#### `run-app APP… [--target TARGET]`

Build and run one embedded app per node on any platform. Put application
names first, then recipe flags, then `--` and any extra `remu_cli` flags.

```sh
# Basic usage (one node):
just run-app hello_world --target riscv32im

# Two nodes, one app each, non-interactive:
just run-app hello_world timer --batch

# Quick test (debug build, host native):
just run-app microbench --target riscv32im --platform host --app-args ref

# Full difftest (release build, remu backend):
# Software-platform tier; RTL (nzea) runs must use --app-args test instead of ref.
just run-app microbench --target riscv32im --app-args ref --batch --difftest remu

# QEMU:
just run-app microbench --target riscv32im --platform qemu

# Spike:
just run-app microbench --target riscv32im --platform spike
```

| Arg | Default | Description |
|-----|---------|-------------|
| `APP…` | required | One app per `--node`: hello_world, timer, microbench, robot_ik, … |
| `--target` | `riscv32i` | ISA target shared by every node: riscv32i, riscv32im, riscv32imac |
| `--platform` | `remu` | App runner: remu, qemu, spike, host, rcore (`qemu`/`spike`/`host`/`rcore` take exactly one app) |
| `--dev` | false | Debug build of the host `remu_cli` |
| `--app-args ARGS` | none | Arguments passed to every embedded app |
| `--difftest REF` | none | Reference model: `remu` or `spike` |
| `--batch` | false | Non-interactive: adds `--batch --startup continue all` |
| `-- REMU_ARGS…` | — | Extra flags forwarded to `remu_cli` (e.g. `--sim-opt`, `--startup`, another `--platform`) |

`run-app` builds one `--node` per app in the order given. All nodes share the
target/ISA and the union of the apps' device and env config; the app order
defines the node ids (`select 0` is the first app).

#### RTL simulation (nzea backend)

To run against nzea RTL instead of a built-in simulator, pass `--platform nzea` to
`remu_cli` **after** `--` (the `--platform` before `--` selects the app runner:
remu/qemu/spike/host/rcore):

```sh
just run-app microbench --target riscv32im --app-args test --batch --difftest remu -- \
  --platform nzea --sim-opt target=core --sim-opt watchdog=3x30
```

- nzea takes exactly one `--node`; multi-node runs are not available on it.
- `--app-args` is baked into the ELF at build time (`REMU_APP_ARGS` env) — always
  rebuild via `just run-app` after changing it; invoking `remu_cli` directly
  reuses the stale ELF.
- Benchmark sizing and watchdog behaviour: see the blockquote under the `nzea`
  sim-options below.

#### `build-app APP [target]`

Build an embedded app without running it.

```sh
just build-app hello_world riscv32im
just build-app microbench riscv32im --platform spike
```

#### `clean-app`

Remove all app build artifacts (`target/app/`).

```sh
just clean-app
```

***

## Part 2 — remu_cli

remu_cli is the command-line interface to the remu simulator/debugger.

### Quick Invocation

```sh
# Via just (recommended):
just run-app hello_world --target riscv32im --batch --difftest remu

# Via cargo directly:
cargo run -p remu_cli --release -- \
  --node path/to/app.elf --isa riscv32im \
  --platform nzea --difftest remu \
  --batch --startup '{' continue '}' \
  --sim-opt watchdog=5
```

### CLI Options

| Option | Default | Description |
|--------|---------|-------------|
| `--node [ELF]` | none | One processor per occurrence; `--node ELF` loads an image, bare `--node` starts it empty; no `--node` = one empty processor |
| `--firmware PATH` | none | Extra M-mode firmware image; its entry becomes the reset PC |
| `--app PATH` | none | Extra user image; its entry is published in the boot info (`app_entry`) |
| `--isa SPEC` | `riscv32i` | ISA spec: riscv32i, riscv32im, etc. |
| `--platform PLATFORM` | `remu` | Simulator backend: remu, spike, nzea |
| `--difftest REF` | none | Difftest reference: remu, spike |
| `--batch` | false | Batch mode: run `--startup` then `quit`; no implicit `continue` |
| `--startup TOKENS...` | empty | Commands to run at startup |
| `--sim-opt KEY=VALUE` | none | Backend-specific options |
| `--app-args ARGS` | none | Arguments written to 0x87FF_F000 for the embedded app |
| `--skill` | false | Print this document and exit |

### Multiple Processors

`--node` defines one processor per occurrence; every node runs on its own
thread inside the harness.

- Only the `--node` image is per-node. `--isa`, `--platform`, `--difftest`, `--sim-opt`,
  `--firmware`, `--app`, and `--app-args` are cloned into every node; each node
  still owns its own memory and devices. `run-app` additionally merges the
  apps' device/env config into one shared set.
- Nodes are numbered from 0. The prompt reads `(platform:node)`; `select N`
  moves the focus, and inspection, `stat`, and breakpoints apply to the focus.
- `continue` runs only the focused node; `continue all` runs every node until
  all have halted or exited. `stop` stops all nodes at their next instruction
  boundary. Commands that inspect a node that is still running are rejected.
- The focused node's UART output prints live. Other nodes buffer a bounded tail
  (256 KiB), flushed by `select N`, and every node's tail is flushed when a
  batch run exits. Cross-node output order is not a timeline.
- There is no shared memory, message channel, or common virtual clock between
  nodes yet. `continue all` just runs the node threads concurrently, so
  cross-node timing is not deterministic and must not be used as a time
  reference.

### Backend Sim-Options (`--sim-opt`)

Pass KEY=VALUE pairs. Scoping is determined by `--platform`. Repeat `--sim-opt`
or pass multiple pairs space-separated.

#### nzea

| Key | Values | Example |
|-----|--------|---------|
| `target` | `core`, `tile` (default: `tile`) | `--sim-opt target=tile` |
| `icache` | a cache geometry, or `none` (tile only) | `--sim-opt icache=none` |
| `dcache` | a cache geometry, or `none` (tile only) | `--sim-opt dcache=none` |
| `watchdog` | `5`, `3x10`, `3x0.5`, `test`, `off` | `--sim-opt watchdog=3x10` |

```sh
--sim-opt target=core watchdog=5            # multiple pairs in one --sim-opt
--sim-opt target=core --sim-opt watchdog=5  # or repeat --sim-opt
```

`icache` / `dcache` are the dump flags of the tile (`none`, or a geometry);
leaving them out keeps nzea's baseline (both caches built). Each combination
has its own model cache directory, so a cached and an uncached tile can be
alternated. `target=core` rejects them.

> **RTL (nzea) runs: benchmark sizing & watchdog**
>
> The nzea backend is ~40-50x slower than the built-in simulators. For
> `microbench` (or any sized app) use the smallest tier on RTL —
> `--app-args test` (~10 s) — and keep `train` / `ref` / `huge` for the
> software platforms (`remu` / `qemu` / `spike` / `host`): `ref` takes
> about an hour on RTL.
>
> The watchdog trips when the core commits nothing for `misses × interval`
> (it is fed per committed instruction, not per cycle), and it is what turns a
> deadlocked DUT into a diagnosable failure: it prints the last commit cycle and
> the run fails as `stalled: no architectural progress` instead of `interrupted`
> (Ctrl+C). If a legitimate workload can go that long without committing —
> e.g. a memory access that takes ages — raise `misses`/`interval`
> (`--sim-opt watchdog=3x30`) rather than disabling it.

### Automation

```sh
# Run to completion (drive program with explicit `continue`):
remu_cli --node app.elf --isa riscv32im --platform nzea --batch \
  --startup '{' continue '}' --sim-opt watchdog=5

# Step N then stop and dump register before quit:
remu_cli --node app.elf --isa riscv32im --platform nzea --batch \
  --startup '{' step 10000 '}' and '{' state reg gpr read x10 '}' --sim-opt watchdog=5

# Warm up, enable waveform, run to completion, print statistics:
remu_cli --node app.elf --isa riscv32im --platform nzea --batch \
  --startup '{' step 10000 '}' and '{' func trace wave-form on '}' and '{' continue '}' and '{' stat print '}' --sim-opt watchdog=5

# Write the same statistics as JSON to a file (no UART output mixed in):
remu_cli --node app.elf --isa riscv32im --platform nzea --batch \
  --startup '{' step 10000 '}' and '{' stat json target/stats.json '}' --sim-opt watchdog=5

# Watchdog with custom misses × interval (2 × 0.5s = 1s timeout):
remu_cli --node app.elf --isa riscv32im --platform nzea --batch \
  --startup '{' continue '}' --sim-opt watchdog=2x0.5

# Two processors: run both, then flush the second node's buffered output:
remu_cli --node a.elf --node b.elf --batch \
  --startup '{' continue all '}' and '{' select 1 '}'
```

### Interactive Commands

| Command | Description |
|---------|-------------|
| `continue [focus\|all]` | Run the focused processor (default), or every processor until all halt/exit |
| `stop` | Stop every processor at its next instruction boundary |
| `select N` | Focus node N (0-based); inspection and live output follow the focus |
| `step [N]` | Step N instructions (default 1) |
| `state reg gpr read X` | Read GPR register X |
| `state reg pc write ADDR` | Set PC |
| `state reg csr ...` | Read/write CSRs |
| `state bus ...` | Memory read/write operations |
| `func trace instruction on/off` | Toggle instruction tracing |
| `func trace wave-form on/off` | Toggle waveform tracing |
| `stat [print\|raw\|<name\|region>]` | Print statistics: everything (`print`, default), raw counters only (`raw`), or one counter/derived entry (its dependency counters included) or a region, by name |
| `stat json PATH [print\|raw\|<name\|region>]` | Write the same selection to `PATH` as a `remu-stat/1` JSON document |
| `breakpoint set ADDR` | Set breakpoint |
| `breakpoint del ADDR` | Delete breakpoint |
| `quit` | Exit |

Commands can be chained with `and` / `or` (**required** between blocks — adjacent `{ ... } { ... }` without an operator is a parse error). Wrap each command in `{ }` to avoid ambiguity:

```
{ step 10 } and { state reg gpr read x5 }
{ state reg pc write 0x80000000 } and { continue }
```

Note: `stat` is platform-declared — nzea reads the RTL's stats schema
(`<Design>.stats.toml`, emitted next to `filelist.f`) for the counters, the
regions, the derived expressions and their formatting; remu hardcodes nothing.
An unknown name fails with the available names/regions; a build without a
schema fails with a clear error (no fallback numbers); an unavailable derived
value prints `n/a (reason)` instead of a fabricated number.

`stat json PATH` writes the same selection to a file instead of the terminal,
as pretty-printed JSON with `"schema": "remu-stat/1"`: one object per region,
and one typed entry per statistic. A counter is
`{"kind":"counter","name":…,"value":42}`; a derived value is
`{"kind":"derived","name":…,"value":0.5,"unit":"","digits":4,"display":"0.5000"}`,
with `value: null` when the expression has no finite result and `display`
keeping the exact printable form. A path (not stdout) is the destination
because stdout also carries the program's own UART prints.

### Exit Codes

- `GOOD EXIT` / `BAD EXIT`: printed at the interactive prompt when the program
  terminates (finisher code 0x5555 vs anything else). `--batch` prints neither and
  signals through the process status instead
- Error output: difftest mismatches, state access errors, deadlock detection
- exit code 0: success; non-zero: failure (check stderr for details) —
  `startup failed` for a failing startup command, `program exited with failure`
  for a program that reported `BAD EXIT`
- with several nodes the status aggregates: a bad exit on any node fails the
  run, a good exit outranks a halt
