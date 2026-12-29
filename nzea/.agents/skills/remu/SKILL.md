---
name: remu
description: Run embedded apps and short nzea RTL difftests through remu, configure per-node runs, capture statistics or FST windows, and interpret batch outcomes.
---

# remu for nzea

Use the sibling checkout's own development environment for its native dependencies. The examples below start in `../remu`. Launch commands through `nix develop --command bash -c '...'` there. Use `--batch` for automation. Prefer a directed ELF or `microbench` at `app-args=test`. Use a finite outer timeout appropriate to the task. A cold model build can dominate it. Distinguish a build timeout from a DUT stall.

## Choose the entry point

Run a small RV32IM core regression with a reference model and the commit watchdog.

```sh
just run-app microbench target=riscv32im backend=nzea difftest=remu app-args=test sim-opt=target=core sim-opt=watchdog=3x5 --batch
```

- Each bare app starts a node. Following `key=value` tokens belong to that app. `target` selects the build ISA. `backend=nzea` selects the DUT. The outer `--platform` selects the app runner and defaults to remu.
- `app-args` participates in the build. Rerun the recipe after changing it. Compare the actual node ELF (`.node0` for the first app), including its digest, across measurements. `just build-app hello_world riscv32im` builds without running.
- Recipe `--batch` appends `--batch --startup continue all`. For custom commands, put **both** `--batch --startup` after `--` and omit recipe-level `--batch`. A bare TUI batch runs only its startup script and can succeed without executing anything.

For a prebuilt ELF, pass one comma-separated `--node` per processor. The TUI uses `platform` inside the node. This example assumes `just asm-elf dep_chain riscv32im` already ran in nzea.

```sh
cargo run -p remu_tui --release -- --node 'elf=../nzea/build/asm/dep_chain-riscv32im.elf,isa=riscv32im,platform=nzea,difftest=remu,sim-opt=target=core,sim-opt=watchdog=3x5' --batch --startup '{ continue } and { stat print }'
```

## Bound a diagnostic window

```sh
just run-app microbench target=riscv32im backend=nzea difftest=remu app-args=test sim-opt=target=tile sim-opt=watchdog=3x5 -- --batch --startup '{ step 128 } and { func trace wave-form on } and { step 256 } and { func trace wave-form off } and { stat json target/window.json }'
```

- Adjust the window to the symptom. `step N` bounds debugger steps. Trap handling can take a non-retiring step. Neither step count nor FST sample index is a global RTL cycle. A subject without commits may step by clock.
- `watchdog=3x5` checks for three consecutive five-second intervals without commits on core/tile. It starts after model loading. A retiring loop keeps feeding it. Preserve stderr, the last commit cycle and any `stalled` diagnostic.
- FST normally lands at `target/trace.fst` under remu. Check `CARGO_TARGET_DIR` or the executable location if redirected. Verify freshness before analysis. A run with tracing off can leave an old file. Preserve needed captures before another trace run.
- `stat json PATH [print|raw|NAME]` writes `remu-stat/1` using the RTL stats schema. Counters include warm-up. For a window delta, snapshot both boundaries and subtract counters before computing ratios. A missing schema or unknown statistic is an error. Keep unavailable derived values null.
- `and` and `or` both sequence commands. Separate blocks explicitly. A command error can prevent later statistics from being written. Capture stderr and check the artifact even when the script requests it. The interactive TUI can cancel pending commands on a breakpoint, interruption or bad exit. Batch can still run inspections after a breakpoint or bad exit.

## Interpret outcomes

A nonzero status indicates failure. Zero can also mean an empty script, step limit, breakpoint or stop. For a full regression, require natural completion, the expected app checks, and no difftest errors. Record partial observations separately. On MMIO steps the current harness synchronizes the reference registers from the DUT and skips the ordinary comparison. Report that coverage boundary when investigating devices.

For multiple nodes use `continue all`. Plain `continue` and `step` target the focus, initially node 0. `select N` redirects inspection and subsequent commands. The TUI keeps separate output panes. Cross-node UART output order does not establish a shared timeline. In the reviewed batch implementation, sequential focused runs can mask a later bad exit after an earlier good exit. See [R1](../../../doc/remu-requirements.md) for the reproducer. Check every node's expected completion.

```sh
just run-app comm_test app-args=mailbox:tx comm_test app-args=mailbox:rx --batch
just run-app comm_test app-args=i2c:tx comm_test app-args=i2c:rx --batch
```

## Backend constraints and version checks

- The DPI channel permits at most one nzea node per process. It can coexist with software nodes. The nzea dispatch accepts RV32I, RV32IM, RV64I and RV64IM. Use `difftest=remu` for RTL verification. RV32IMF and nzea with a Spike reference are unsupported here.
- Specify `sim-opt=target=core` or `sim-opt=target=tile` explicitly. `nzea_target.rs` defaults to core even though the bundled guide says tile. Repeat `sim-opt=` for different keys. Only tile accepts `icache` and `dcache`, each a geometry or `none`. Omission keeps the generator baseline. The remaining keys are `watchdog` and `action`. Flash is a separate hardware operation. Generator flags for LSQ, BPU and TCM are not accepted by this backend yet.
- When remu changes, inspect `remu_tui/src/skill.md` or run `target/release/remu_tui --node --batch --skill` with a current binary. The parser requires `--node` even for `--skill`. For disagreements check `remu_app/hal/xtask/src/cli.rs`, `remu_tui/src/{flow/option,boot/mod,batch}.rs` and `remu_simulator/simulators/nzea/src/`. Check the current working tree as well as committed history.
