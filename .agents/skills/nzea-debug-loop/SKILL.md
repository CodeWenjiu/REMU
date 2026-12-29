---
name: nzea-debug-loop
description: Five-step debugging cycle for nzea RTL bugs — simulate with remu, inspect waveforms with pulse, write a minimal testbench to reproduce, fix the RTL, then re-simulate to confirm. Use when a simulation fails, difftest mismatches, or performance anomalies are observed.
---

# RTL debugging in remu

Use this skill when a simulation with the cosim backend fails, produces a difftest
mismatch, or shows suspicious performance behavior that needs root-cause
analysis and a fix.

The debugging cycle is **simulate → observe → reproduce → fix → verify**.

## Step 1 — Capture the symptom

Load the [remu skill](../remu/SKILL.md) for the current per-node CLI, the short regression and the bounded waveform example. Use the default `nix develop` shell at the workspace root for both `remu_tui` and the Rust/CIRCT generator `rtl_cli`. Start with an existing trace or a small directed ELF when possible. For microbench use `app-args=test`, `backend=cosim`, `difftest=remu` and a commit watchdog. Choose `sim-opt=target=core` or `sim-opt=target=tile` to match the failing model.

Record the actual ELF, node, model configuration, stop reason, first differing PC and field, and any relevant statistics. A zero status after stepping or hitting a breakpoint only confirms the batch command ran. MMIO may resynchronize the reference without comparing that step. Keep the original failure log, since a command error can skip a trailing `stat json`.

When a waveform is needed, use the short window in the remu skill. Place the start before the suspect transaction and verify the FST is fresh. Preserve the original capture before rerunning. For IPC over a subwindow use differences in commit and cycle counters taken at both boundaries. Statistics after warm-up include the warm-up itself.

## Step 2 — Locate the first divergent event

Load the [Pulse skill](../pulse/SKILL.md) and run `just pulse --wave <file> info` from the workspace root. Confirm the clock, hierarchy and sample range with `info`, `scope` and `signal`. A mid-run capture starts a local sample sequence. Align on a known retirement, PC or transaction before relating it to a simulator cycle.

Use `property --count` with a bounded `--cycles` range for totals. Sample a few payloads at matches and check both endpoints of outstanding transactions. Unequal request and response counts may reflect transactions crossing the window boundary. Establish the offending signal, its expected value and the first cycle where the observed behavior violates the protocol before assigning a cause.

## Step 3 — Reproduce (write a testbench)

**Goal**: Encode the root event discovered in Step 2 into a minimal module
testbench that **fails** on the current code.

### Entry
Root event description from Step 2, plus knowledge of which module(s) need
to be instantiated.

### Execution

1. Place the reproduction as a Rust integration test in the owning crate:
   `crates/rtl/<crate>/tests/<descriptive_name>.rs`. An `rtl_core` module
   usually goes in `crates/rtl/core/tests/`; a DSL-level unit goes in
   `crates/nzea/dsl/tests/`.

2. No build-system entry is needed: Cargo discovers `tests/*.rs`
   automatically, and `nzea_test` is already a dev-dependency of the
   generator crates. Use `nzea_test::simulate(&design, "ModuleName", tb)` to
   lower native bytecode with `firtool`, compile `design.sv` and the
   SystemVerilog testbench with `iverilog -g2012`, run `vvp`, and require
   `BEHAVIOR_PASS` in the output. For a custom flow use
   `nzea_test::lower` and `nzea_test::run`.

3. Write a SystemVerilog testbench in a Rust raw string that instantiates the
   target module (or a small DUT wrapper) and provides a fake bottom bus
   (accept req instantly, reply with configurable delay) and observation
   outputs (counters, state signals). Start from a nearby test in
   `crates/rtl/core/tests/` for the port naming and lower/run pattern.

4. The test must:
   - Drive the exact scenario from Step 2
   - Assert the **correct** behavior (which the bug violates)
   - **Fail** when run against the current (buggy) code

### Exit gating
- [ ] Test compiles: `cargo test --locked -j 2 -p <crate> --no-run`
- [ ] Test **fails** with a clear assertion message that describes the bug
      (`cargo test --locked -j 2 -p <crate> -- <test_name> --test-threads=2`)
- [ ] The failure description matches the root event from Step 2

**Do NOT proceed to fix until the testbench fails.** A passing testbench
does not reproduce the bug and will not protect against regression.

---

## Step 4 — Fix (modify RTL until testbench passes)

**Goal**: Change the minimal amount of RTL to make the testbench pass.

### Entry
Failing testbench from Step 3.

### Execution

1. Read the failing assertion to understand exactly what behavior is wrong.
2. Locate the responsible RTL line(s) under `crates/rtl/` — the test already
   targets the right module, so the search space is small.
3. Make the minimal fix. Prefer:
   - Reuse existing infrastructure (e.g. the PLRU in
     `crates/rtl/cache/src/replace.rs` rather than writing a new
     replacement policy)
   - Single-line or few-line changes over restructures
4. Run only the failing test until it passes:
   ```nu
   just test-match <crate> <test_name_substring>
   ```
5. Run the full crate test suite to guard against regressions:
   ```nu
   just test <crate>
   ```

### Exit gating
- [ ] The specific test that reproduced the bug now **passes**
- [ ] All other tests in the same crate **still pass**
- [ ] No new warnings or compilation errors

---

## Step 5 — Verify on the same workload

Repeat the smallest failing workload with the same ELF, ISA, layer, cache settings and comparison policy. Verify the original symptom is gone. For performance changes compare equivalent windows and report IPC and cycle deltas. For a complete regression use the remu skill's recipe-level `--batch` on the test tier without waveform capture. Require the program's success checks and natural exit. Keep step-limited runs separate. Extend the run only if necessary to reach the original failure or explicitly requested.

After Rust/CIRCT RTL edits, run `just dump --target core --isa riscv32i --flow yosys` to check generation for the hardware flow. For timing-sensitive changes compare `just sta` reports for the same target and ISA, including the endpoint, path delay, slack and frequency. Record affected tests, the before/after metrics and any unverified coverage. Leave commits to explicit user authorization.
