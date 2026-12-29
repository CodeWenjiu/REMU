# remu

**English** | [简体中文](README_zh.md)

remu brings a RISC-V simulator, debugger, processor designs, and applications into one Rust workspace. Run a program on the built-in `remu` instruction set simulator, then switch to `cosim` to debug the RTL with the same commands.

The processors are written in [nzea](crates/nzea/dsl/README.md), a hardware description language embedded in Rust. On demand, `cosim` runs the workspace's `rtl_cli` to generate SystemVerilog through CIRCT, then builds and loads a cycle model with Verilator.

## Quick start

Install [Nix](https://nixos.org/download.html) with `nix-command` and `flakes` enabled. Clone remu and enter its development shell.

```text
git clone --recurse-submodules https://github.com/CodeWenjiu/REMU.git remu
cd remu
nix develop
```

For the software simulator or Pulse alone, use `nix develop .#software`. Use the default `nix develop` for RTL generation, cosim, and workspace-wide tests. If you already use direnv, `direnv allow` loads the default environment through [`.envrc`](.envrc).

Start with a bare-metal program on the software model. It should print `Hello World` and `Answer: 42`.

```nu
just run-app hello_world target=riscv32im --batch
```

Next, run [microbench](crates/app/bins/microbench) on the RTL, check it against the software model, and save a JSON report.

```nu
just run-app microbench target=riscv32im backend=cosim difftest=remu app-args=test --batch -- --run-report target/microbench.json
```

The first run generates and compiles the model automatically, without a separate nzea build or `just dump`. The small `app-args=test` workload should print `PASS` for each benchmark. For a scored run on the software model, use `just run-app microbench target=riscv32im app-args=ref --batch`.

## Run and debug applications

`just run-app` selects applications from [`crates/app/bins`](crates/app/bins). On the default `--platform remu`, each application starts a CPU node. Options following an application name apply to that node until the next application name.

| Node option | Purpose |
| --- | --- |
| `target=riscv32im` | Set the application build target and node ISA. Defaults to `riscv32i`. |
| `backend=remu` / `backend=cosim` | Run the built-in software model (default) or the RTL cycle model. |
| `difftest=spike` / `difftest=remu` | Enable differential testing against the specified reference model. Off by default. |
| `app-args=test` | Supply application arguments. Bare-metal builds embed them in the program. |
| `sim-opt=target=tile` | Set a backend option. Repeat `sim-opt` for distinct keys. |

For example, these two nodes run the same program. One sends messages through a mailbox and the other receives them.

```nu
just run-app comm_test app-args=mailbox:tx comm_test app-args=mailbox:rx --batch
```

Omit `--batch` to enter the interactive debugger. Try `step 5` to execute five instructions, `state reg pc read` to inspect the PC, and `continue` to resume. With multiple nodes, `select 1` selects the second node, `continue all` starts all nodes, and `stop` halts execution. Type `help` to list commands.

The `run-app` shortcut `--batch` automatically runs `continue all`. To supply your own startup commands, pass the debugger arguments after `--`. This example runs five instructions, prints the PC, and exits.

```nu
just run-app hello_world -- --batch --startup step 5 and state reg pc read
```

### Choose a platform

`--platform` applies to the whole invocation. The first command below uses Spike as an in-process reference for remu. The second runs the application in the standalone `spike` executable.

```nu
just run-app hello_world target=riscv32im difftest=spike --batch
just run-app hello_world target=riscv32im --platform spike
```

The in-process reference builds on demand from the [Spike submodule](.gitmodules). If you cloned without submodules, run `git submodule update --init --recursive` first. The Nix environment provides the standalone executable.

`--platform host` runs a native application, `--platform qemu` invokes `qemu-system-riscv32`, and `--platform rcore` runs a user program under RV64IM firmware and the [rCore kernel](crates/app/rcore/README.md). Each of these platforms and standalone Spike takes one application per invocation. The application must support that platform.

```nu
just run-app hello_world target=riscv64im --platform rcore --batch
```

### Load an ELF directly

`just build-app` takes the build target as its second positional argument. If you already have an ELF, launch the debugger with `just run` for a release build or `just dev` for a debug build.

```nu
just build-app hello_world riscv32im
just run --node 'elf=target/app/riscv32im-unknown-none-elf/release/app_hello_world,isa=riscv32im,platform=remu' --batch --startup continue all
```

When invoking the debugger directly, `platform=cosim` inside `--node` corresponds to `backend=cosim` in `run-app`. Direct `--batch` mode only executes commands supplied through `--startup`. See `just run --help` for the available options.

## ISA and differential testing

The [debugger](crates/remu/debugger/src/boot.rs) accepts the node ISAs below. Use the full `riscv` prefix in `isa=`. [Application builds](crates/app/xtask/src/target.rs) also depend on the Rust toolchain and the application. For example, the simulator can load an RV64I ELF, but the current toolchain has no `riscv64i-unknown-none-elf` target.

| Node ISA | `remu` | `cosim` |
| --- | :---: | :---: |
| `riscv32i`, `riscv32im`, `riscv32imf` | ✓ | ✓ |
| `riscv64i`, `riscv64im` | ✓ | ✓ |
| `riscv32i_zve32x_zvl128b`, `riscv32im_zve32x_zvl128b` | ✓ | — |

A process can run at most one cosim node alongside any software nodes. For cosim or RV32IMF, the only supported differential reference is `difftest=remu`.

The [test harness](crates/remu/harness/src/harness.rs) compares register state and, for RV32IMF, instruction retirement records. On memory-mapped I/O (MMIO) accesses, it copies the node's registers to the reference model. This explains why `compared_commits` can be lower than `commits`.

In the quick start's `target/microbench.json`, inspect `nodes[0]` for these measurements.

| Field | Meaning |
| --- | --- |
| `commits` | Instructions retired by the node |
| `compared_commits` | Retirements checked against the reference |
| `mmio_syncs` | Register synchronizations triggered by MMIO |
| `cycles` | Simulated RTL cycles |
| `simulation_ms` | Time spent running the simulation on the host, in milliseconds |

## Inspect RTL and waveforms

cosim runs `core` by default. Set `sim-opt=target=tile` to run the Tile, or follow the [external core guide](subjects/README.md) to prepare another design. With `sim-opt=watchdog=3x5`, the watchdog checks progress every five seconds and stops simulation after three consecutive checks with no retired instructions.

The model cache lives under `target/remu-so/cosim/<target>/<isa>/`. In the logs, `generation=hit` means cosim reused the generated design and `cache=hit` means it reused the Verilator shared library. To inspect the SystemVerilog, `filelist.f`, and `resolved-config.json` separately, export them to a directory of your choice.

```nu
just dump --target core --isa riscv32im --flow verilator --out-dir build/inspect-core
```

Run the following example in Nushell (`nu --no-config-file`) inside the development shell. It saves a single-node run, replays it from reset, and captures a waveform for cycles 1 through 100. Each recording needs a fresh directory.

```nu
let run = $'target/hello-(random uuid)'
let wave = $'($run)-wave'
let args = [hello_world target=riscv32im backend=cosim difftest=remu --batch]

just run-app ...$args -- --artifacts $run
just run-app ...$args -- --replay ($run | path join manifest.json) --artifacts $wave --wave-window '1..100'
just pulse-run $wave 1 --scope '*debugger' --signals trace.valid,trace.bits.rd_index,trace.bits.rd_value --json
```

`--wave-window` uses cycle numbers. The second argument to `pulse-run` is a retirement sequence number. Both start at 1. This example reads the writeback signals just before the rising edge where the first instruction retires. To inspect an existing waveform, try `just pulse --wave crates/pulse/cli/tests/reversed.vcd info`.

## Source and tests

| Directory | Contents |
| --- | --- |
| [`crates/remu`](crates/remu) | Interactive frontend, debugger, test harness, simulators, ISA, state, and devices |
| [`crates/app`](crates/app) | Applications, HAL, shared libraries, rCore, and the `xtask` build tool |
| [`crates/nzea`](crates/nzea/dsl/README.md) | Hardware description language, CIRCT bindings, testing, and signal metadata |
| [`crates/rtl`](crates/rtl/README.md) | [Processor core](crates/rtl/core/README.md), Tile, peripherals, FPGA designs, and RTL generator |
| [`crates/pulse`](crates/pulse) · [`crates/bench`](crates/bench) · [`crates/probe`](crates/probe) | Waveform analysis, benchmarking, and board debugging |

The simulator and RTL share the [platform map and timing constants](crates/remu/platform), [statistics format](crates/remu/stat), and [design options](crates/rtl/config). The software model can run without loading CIRCT or generating hardware.

Run `just` to list the [recipes](justfile). `just test` covers nzea, RTL, and related shared packages. `just test xtask` tests a single package. Use `cargo test --workspace --locked` for the whole workspace. The [floating-point tests](crates/rtl/core/src/fp/hardfloat.nu) download `HardFloat-1.zip` from `www.jhauser.us` if it is missing from `build/fp32/`.

## Acknowledgments and licensing

[NEMU](https://github.com/NJU-ProjectN/nemu) inspired remu's single-stepping and state inspection workflows. The microbench port is based on [AM kernels](https://github.com/NJU-ProjectN/am-kernels). See the individual components and third-party sources for their license terms.

*This documentation was written with AI assistance.*
