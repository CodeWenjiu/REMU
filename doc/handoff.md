# nzea Core handoff · 2026-12-17

**Resume at `4cccc5ba` on `master`.** The last completed task improved integer issue throughput while keeping both RV32I and RV32IM above the 1 GHz pre-layout target. The user wants to work on Core and let real debugging needs guide Pulse development. No further RTL change was selected at handoff.

Read [AGENTS.md](../AGENTS.md), the [roadmap summary](roadmap.md) and the [latest measurements](../goal/core-baseline.md#gpr-forwarding-and-issue-throughput) first. The later sections of the measurement file include older baselines. Use the revision and measurement boundary when comparing numbers.

## Check the transfer before building

The source checkout was clean before this note was written. Its local `origin/master` pointed at `c086132a`, two commits behind `master`. The remote was not queried. A fresh clone may therefore lack both the Pulse changes and the most recent Core work. This note is a separate file until committed or copied. On the destination, run these read-only checks from the repository root.

```bash
git --no-pager status --short --branch
git --no-pager log -4 --oneline
git --no-pager merge-base --is-ancestor 4cccc5ba6520758ddb7b689387b79a7b7b945e7b HEAD
git --no-pager submodule status -- .zaozi
```

The ancestry check exits 0 when the Core commit is present in the current history. A missing object or nonzero status warrants checking the transferred checkout before diagnosing a regression. The pinned `.zaozi` submodule is `985c75ba6b0156a2633503ce91c0adb4016e8176`. A leading minus in submodule status means it has not been initialized. Local Ivy packages, `build/`, `target/` and waveforms are machine-local. The smoke test below regenerates its own program and trace.

| Revision | Meaning |
| --- | --- |
| `ba5b4b69` | A0 integer comparison point before the control-core refactor |
| `c086132a` | Control-core refactor and first 1 GHz integer timing closure |
| `b092c157` | Pulse query-plan sharing, Nushell tooling and debug documentation. Use this as the immediate pre-optimization comparison |
| `4cccc5ba` | Overlapping GPR writes, youngest-writer forwarding, branch and CQ timing changes, directed tests and updated measurements |

The sibling `../remu` checkout was at `34c97ba` with its own uncommitted changes. Preserve that work separately if moving it. [remu requirements](remu-requirements.md) were assessed against an older `41dac3b` working tree. Recheck the relevant behavior before relying on its status table. The local integer smoke test does not use remu.

## What changed in Core

Scala 3 and zaozi generate a single-issue, in-order Core. Independent operations can complete out of order. The completion queue (CQ) retires one instruction at a time in order. The reference configuration uses CQ4, Execute bypass, Bimodal(64, 4) and no RAS. A depth of zero selects blocking execution.

- [CompletionQueue.scala](../nzea_core/src/back/completion/CompletionQueue.scala) keeps every retirement record. Allocating a newer writer to the same nonzero GPR clears the older entry's `ownsRd`. A late response may finish that older entry without restoring its forwarding rights. A simultaneous pop and push preserves occupancy, and the new allocation wins if they reuse a slot.
- [Forward.scala](../nzea_core/src/back/forward/Forward.scala) and [OperandRead.scala](../nzea_core/src/middle/isu/OperandRead.scala) give the execution slot priority over the unique visible CQ writer. If the youngest producer is unavailable, the reader must wait. Reading an older ready value would be incorrect. Keep the original CSR serialization and store, MMIO, interrupt and FENCE boundaries.
- [Bru.scala](../nzea_core/src/back/int/Bru.scala) prepares both outcomes before the unsigned comparison resolves. The CQ precomputes both possible occupancy changes. A trial direction-table rewrite was discarded. The timing constraints and platform clocks stayed unchanged.
- [issue_order.sv](../nzea_core/test/issue_order.sv) checks the consecutive `x5` writes behind a delayed load and the dependent `x18` pair. [queue_order.sv](../nzea_core/test/queue_order.sv) returns two loads to the same GPR in reverse order and checks both forwarding and retirement.

## What passed

| Default Core | A0 → previous → current cycles | Current commits / IPC | Estimated MHz | Setup / hold at 1 GHz | Cell area vs previous |
| --- | ---: | ---: | ---: | ---: | ---: |
| RV32I | 50 → 52 → 49 | 15 / 0.3061 | 1026.581 | +26 / +67 ps | 44,227.40 (−1.99%) |
| RV32IM | 99 → 93 → 90 | 22 / 0.2444 | 1019.464 | +19 / +67 ps | 66,495.52 (+0.75%) |

Count rising edges after reset through retirement of the MMIO finisher, inclusive. The testbench prints five additional cycles of drain. The expected PASS totals are 54, 95, 56 and 129 for RV32I, RV32IM, RV64I and RV64IM respectively. In Pulse, the default RV32I trace shows `x5` issuing at 17 and 18, then `x18` at 45 and 46. The trace clock starts three cycles before the testbench counter. Compare `(next_pc, rd, value, mmio, csr)` by retirement order through the finisher. Later spin instructions skew raw commit counts.

The last pass covered the four integer ISAs at depth 4, RV32IM at depths 0, 2, 4 and 8, reverse load responses at 2, 4 and 8, and directed memory, branch, interrupt, fence and reset cases. Both mapped integer cores had zero setup and hold TNS and zero Yosys check problems at the H7CL typical corner, 1.2 V and 25 °C. The margins are small. Post-route frequency, other corners and power remain open. The earlier 520 MHz RV32IMF result and control workload numbers predate `4cccc5ba`.

## Short reproduction on a new machine

Run from the nzea root with Nix available and the pinned submodule populated. On a fresh local Ivy cache or after changing zaozi, publish once with `nix develop --command bash -c 'just zaozi-publish'`. Generate the default RTL and build Pulse only if needed.

```bash
nix develop --command bash -c 'just dump --target core --isa riscv32i --flow yosys'
nix develop --command bash -c 'cargo build --release -p pulse_cli'
```

This one-program check uses the existing assembler and the generated file list. It was exercised on the source machine with the current RTL and CLI. Expect `ISSUE_ORDER PASS cycle=54` and one Pulse sample with value `49`. The temporary trace may disappear when the Nix shell exits.

```bash
nix develop --command bash -c '
  set -eu
  root=$PWD
  rtl=$root/build/core/yosys/riscv32i
  work=$(mktemp -d)
  echo "Working directory: $work"
  nu -n nzea_core/test/asm/build-elf.nu issue_order riscv32i "$work"
  llvm-objcopy -O binary --only-section=.text "$work/issue_order-riscv32i.elf" "$work/code.bin"
  od -An -v -w4 -tx4 "$work/code.bin" > "$work/code.hex"
  cd "$rtl"
  iverilog -g2012 -s tb -f filelist.f -o "$work/test.vvp" \
    -Ptb.QUEUED=1 -Ptb.EXECUTE=1 -Ptb.IU=102 -Ptb.DU=6 -Ptb.HAS_M=0 \
    -Ptb.WORDS=$(wc -l < "$work/code.hex") "$root/nzea_core/test/issue_order.sv"
  cd "$work"
  timeout 4s vvp test.vvp +wave
  "$root/target/release/pulse_cli" --wave trace.vcd eval --eval "sample(commit && mmio,cycle+1)"
'
```

For RV32IM, generate `riscv32im`, substitute that ISA in the RTL directory, assembler command and ELF filename, and set `-Ptb.HAS_M=1`. Expect 95 and 90. If timing needs rechecking, use `nix develop --command bash -c 'CLK_FREQ_MHZ=1000 just sta --target core --isa riscv32i'` and the corresponding `riscv32im` command. Inspect `build/core/yosys/<isa>/synth/{NzeaCore.rpt,synth_stat.txt,synth_check.txt}`. These are separate synthesis jobs. Skip them for routine onboarding.

## Suggested next decision

The first useful follow-up is to measure whether the issue gain carries over to the existing short control kernels. With user authorization for the work, inspect [the control check](../nzea_core/test/control/check.nu) and run `nix develop --command bash -c 'just test-control'` with the default two profiles. Compare the 56 output words and cycle counts with the [matched control results](../goal/core-baseline.md#a0-a4-and-a5-matched-control-kernels). The prior whole-run counts were 77,480 for IM and 12,787 for IMF. Investigate a mismatch or regression with a bounded trace before choosing another RTL change. If optimizing FP, remeasure integrated RV32IMF timing on this revision first.

Other roadmap gaps remain. A1 still needs plan-driven ports, conflicts and routing. A2 still formats queued loads inside the CQ. A5 lacks external floating-point differential coverage. A6 needs Tile timing closure. A7 already has a measured device bottleneck at 50 MHz. Eight waypoints consumed 813,364 cycles against an 800,000-cycle frame before inverse kinematics. Check the existing platform devices and workload timing before requesting additional device specifications. The Core STA target does not change that platform budget.

## Working agreements to carry over

- Communicate with the user in Chinese. Follow the current checkout's AGENTS.md. Source changes require an explicit request. Each Git write requires specific approval. Earlier commit approvals are spent. Board work requires a separate request.
- Keep verification short. Prefer directed tests and `microbench` at `test` size. Avoid full matrices, large simulations and whole-run traces by default. Use the nzea development shell for local work and remu's own shell for remu. Keep Mill on `--no-server`. After Scala edits run the RV32I dump above.
- Preserve at least 1 GHz on RV32I and RV32IM while tracking IPC, area and workload time. Raise floating-point frequency where practical. Report which measurements were actually repeated.
- Use [Pulse](../.agents/skills/pulse/SKILL.md) on real traces. Start with a minimal expression, then compose existing operations and module-local events. Prefer reusable standard-library semantics over one-off commands. Use Nushell for new scripts where practical. See the [debug loop](../.agents/skills/nzea-debug-loop/SKILL.md) and [remu workflow](../.agents/skills/remu/SKILL.md) when relevant.
