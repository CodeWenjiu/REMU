# remu

**English** | [简体中文](README_zh.md)

**remu** is a **RISC-V** execution and debugging stack written in **Rust**. It pairs an interactive front-end with pluggable CPU simulators, optional **differential testing** against a reference model, and a **cycle-accurate RTL co-simulation** backend (cosim, driven through Verilator).

> **Submodule layout:** this repository is a **git submodule** inside the larger **[chip-dev](https://github.com/CodeWenjiu/chip-dev)** project. Because of **workspace / path dependencies**, it is **not fully self-contained** yet. To **build and run tests locally**, clone **[chip-dev](https://github.com/CodeWenjiu/chip-dev) in full** (including submodules, e.g. `git clone --recursive https://github.com/CodeWenjiu/chip-dev.git`) and work from that tree—not from a standalone checkout of `remu` alone.

---

## Acknowledgments

This project is **inspired by and draws on ideas from [NEMU](https://github.com/NJU-ProjectN/nemu)** (Nanjing University’s educational ISA simulator). The overall workflow—stepping, state inspection, and bring-up patterns familiar from the NEMU ecosystem—heavily influenced remu’s design. **Thank you to the NEMU / Project-N authors and community** for the excellent reference implementation and documentation.

---

## Performance

The interpreter core is optimized for steady-state execution: decode/dispatch is a single flattened jump table, the instruction cache aliases decoded state directly, the PC lives in registers across batch runs, and hot-path memory access is a software-TLB (addend) with no error construction on hit.

The built-in benchmark is `remu_app/bins/microbench` (ported from the [AM microbench](https://github.com/NJU-ProjectN/am-kernels) suite), scored relative to a reference CPU. On the author's laptop (Core Ultra 5 125H):

| Simulator   | microbench `ref` score | guest wall time |
|-------------|-----------------------:|-----------------:|
| **remu**    | **~3800**              | ~4.5 s           |
| Spike       | ~3700 (with `--real-time-clint`) | ~7 s   |

> The two simulators are within ~10% of each other in raw host cycles. Older READMEs reported a ~2-3× "Spike advantage" — that was an artifact of Spike's default mtime advancing by **instruction count** rather than wall clock, which made its guest-reported times ~3.5× too fast. `just run-app … --platform spike` now passes `--real-time-clint` so guest times are comparable across platforms.

Scores vary with CPU frequency scaling (check your `scaling_governor`), compiler, and load; treat them as ballpark. For a frequency-independent comparison use `perf stat -e cycles` over the run.

**Reproduce** (from this repository):

```bash
just run-app microbench target=riscv32im app-args=ref --batch
just run-app microbench target=riscv32im app-args=ref --platform spike
```

---

## Architecture: decoupled front-end & pluggable backends

remu **separates the debugger / CLI (front-end) from the execution engine (back-end)**:

- **Multiple simulators** plug in as backends: `remu` (built-in Rust ISA model), `spike` (vendored C++ reference), and `cosim` (Verilator RTL co-simulation).
- **Differential testing (difftest)** is integrated: the DUT and a **reference model** advance in lockstep; register and memory state are compared to catch semantic mismatches early (per-node `difftest=remu` / `difftest=spike`).
- **Hardware / RTL** runs through `cosim`. Verilator builds a cycle model that exchanges data with remu over DPI and supports the same debugger and difftest workflow.
- `platform=none` runs the front-end without a simulator (e.g. for debugging commands only).

This layout keeps the UI and debugging workflow stable while you swap or combine **fast functional models**, **cycle-accurate RTL**, and **golden references**.

---

## Supported ISAs

**RV32** (the per-node default is `isa=riscv32i`):

| `isa` example | M | Vector (Zve32x, VLEN 128) |
|-----------------|---|---------------------------|
| `riscv32i` / `rv32i` | | |
| `riscv32im` / `rv32im` | ✓ | |
| `rv32i_zve32x_zvl128b` | | ✓ |
| `rv32im_zve32x_zvl128b` | ✓ | ✓ |

Full matrix details and target-string handling live in [`remu_app/hal/remu_hal/README-targets.md`](remu_app/hal/remu_hal/README-targets.md).

---

## Repository layout (overview)

| Area | Role |
|------|------|
| `remu_tui` | Interactive panes and batch scripts; selects CPUs, coordinates `continue all` and `stop`, and wires shared devices |
| `remu_debugger` | One `Debugger` per CPU, with its own worker thread, commands and stop flag |
| `remu_harness` | One `Harness` per debugger, running the DUT and optional difftest reference on that thread |
| `remu_simulator` | Simulator abstraction and concrete backends: `simulators/remu`, `simulators/spike`, `simulators/cosim` |
| `remu_state`, `remu_types`, `remu_isa` | Architectural state, buses/devices, ISA typing |
| `remu_app/{hal,libs,bins}` | Embedded HAL (`riscv-rt`, `embedded-hal`, `embedded-io`, …) and runnable `no_std` apps: `hello_world`, `collection`, `display`/`shader`, `microbench`, `mnist`, `nes`, `slint` — **[remu_app/hal/remu_hal/README.md](remu_app/hal/remu_hal/README.md)** · [中文](remu_app/hal/remu_hal/README_zh.md) |

The `remu_state` bus models memory regions and devices (UART 16550, SiFive test finisher, CLINT, plus interactive `display`/`mouse`/`keyboard` backed by a winit window, a cross-node `mailbox` FIFO whose RX-ready line is a machine external interrupt, and a byte-level I2C bus with a built-in register target). Device/memory configs can come from files via `--dev-base` / `--mem-base`.

---

## Environment & workflow (Nix, direnv, just)

The **supported developer environment is Nix-managed** via [`flake.nix`](flake.nix): **Rust nightly** (with `rust-src`, `clippy`, `rust-analyzer`, `llvm-tools-preview`), **RISC-V bare-metal targets** (`riscv32i` / `im` / `imac` `unknown-none-elf`), **Verilator**, **clang/libclang**, **mold**, **qemu**, **Nushell** and **`just`**.

### Nix + direnv

1. Install [Nix](https://nixos.org/download.html) with **flakes** enabled (`experimental-features = nix-command flakes` in `nix.conf`).
2. Install [direnv](https://direnv.net/) and **hook it into your shell** (bash/zsh/fish).
3. Optional: [nix-direnv](https://github.com/nix-community/nix-direnv) to cache the dev shell and speed up loads.
4. Clone the repo, `cd` into it, run **`direnv allow`** when prompted (`.envrc` uses **`use flake`** so entering the directory loads the dev shell).

**Without Nix:** you must supply a compatible **Rust nightly** (workspace uses **Edition 2024**), the same **RV32 bare-metal** targets, and host tools yourself—the flake is the reference setup.

### just

Day-to-day commands go through **[just](https://github.com/casey/just)** using the root [`justfile`](justfile). Recipes and `xtask print` programs run in Nushell (`nu --no-config-file`), provided by the Nix shell. You can invoke `just` from any shell.

| Recipe | What it does |
|--------|----------------|
| `just` | List all recipes |
| `just build` | Debug build: `cargo build -p remu_tui` |
| `just run -- ARGS…` | **Release** `remu_tui` with `RUST_BACKTRACE=1` |
| `just dev -- ARGS…` | **Debug** `remu_tui` with `RUST_BACKTRACE=1` |
| `just build-app APP [TARGET]` | Build embedded crate `remu_app_{APP}` via **xtask** (default target `riscv32i`) |
| `just run-app APP…` | Build one app per CPU and run them under remu; per-CPU keys: `target`, `backend`, `difftest`, `sim-opt` (see [`remu_app/hal/remu_hal/README-targets.md`](remu_app/hal/remu_hal/README-targets.md) for target shorthands e.g. `riscv32im_zve32x_zvl128b`) |
| `just clean-app` | Remove `target/app` and `target/app_zve32x` |
| `just clean-all` | `cargo clean` |

Examples:

```bash
just run -- --help
just run-app hello_world
just run-app mnist target=riscv32im_zve32x_zvl128b
just run-app hello_world timer --batch    # two nodes, one app each
just run-app comm_test app-args=mailbox:tx target=riscv32i comm_test app-args=mailbox:rx target=riscv32im --batch    # per-node target
just run-app microbench target=riscv32im backend=cosim difftest=remu app-args=test sim-opt=watchdog=3x5 --batch
just run-app comm_test app-args=mailbox:tx comm_test app-args=mailbox:rx --batch    # cross-node mailbox + RX interrupt
just run-app comm_test app-args=i2c:tx comm_test app-args=i2c:rx --batch    # cross-node I2C
```

**`run-app` platform selection:** the `--platform` recipe argument routes to different runners:

| `--platform` | Behavior |
|--------------|----------|
| `remu` (default) | Run under `remu_tui` with the built-in simulator |
| `spike` | Build a Spike-appropriate ELF and run it under the native `spike` binary with `--real-time-clint` |
| `qemu` | Run under `qemu-system-riscv32` |
| `host` | Run the app natively on the host (Rust `std`) — no simulator |

**`run-app` flags:** the recipe takes explicit options; put the app names first and the options after them.

| Flag | Effect |
|------|--------|
| `--dev` | Run the host `remu_tui` in debug mode; the embedded `remu_app_*` stays `--release` |
| `--batch` | Non-interactive: adds `--batch --startup continue all` |
| `-- REMU_ARGS…` | Forward extra flags to `remu_tui` (e.g. `--startup`, another `--node`) |

On `remu`, repeating a run automatically reuses the host binary and per-node ELFs when build inputs match. Missing or stale artifacts go back through Cargo.

Use `backend=cosim` with `just run-app` or `platform=cosim` in a `--node` argument. The `remu_simulator_cosim` backend uses the Rust/CIRCT generator in `../nzea` (override with `NZEA_DIR`) and caches each model at `target/remu-so/cosim/<target>/<isa>/<slug>/libcosim.so`.

Each `APP` is one self-contained CPU; following `KEY=VALUE` tokens configure it: `target`, `backend`, `difftest`, `app-args`, `sim-opt`. There are no shared runtime defaults.

Example: run **microbench** on **remu** at `ref` scale, non-interactively:

```bash
just run-app microbench target=riscv32im app-args=ref --batch
```

Example: run **mnist** with **Spike** as difftest reference:

```bash
just run-app mnist target=riscv32im_zve32x_zvl128b difftest=spike
```

Example: two nodes with difftest enabled:

```bash
just run-app hello_world target=riscv32im difftest=remu timer target=riscv32im difftest=remu --batch
```

### Plain Cargo (inside the shell)

```bash
cargo build --release -p remu_tui
cargo run -p remu_tui --release -- …
```

---

## License

Component licenses may differ (e.g. vendored Spike carries its own `LICENSE`). See individual crates and third-party trees for details.

---

*This documentation was produced with the assistance of AI tools. It may contain errors or omissions; please verify critical details against the source code and your own testing.*
