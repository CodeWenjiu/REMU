# Core implementation and next steps

The design direction and acceptance gates are in [the control-core roadmap](../doc/roadmap.md). This file tracks the working implementation. The September measurements below describe an earlier design, not the current RTL.

## Small BTB replacement

On 2026-12-17 the default RV32IM control run took 65,772 cycles, down 3.42% from the [shortened front end](#fetch-and-decode-latency) and 10.49% from `4cccc5ba`. The three runs used CQ4, Execute bypass, bimodal 64:4 and no RAS. The two front-end changes share the same working tree.

For tables of up to four entries, [Btb](../nzea_core/src/front/ifu/bp/Btb.scala) leaves the first fill of an empty slot eligible for immediate eviction. An accepted update to an occupied slot protects it against the next 15 conflicting taken updates. A matching word offset within a 4 KiB page or two consecutive taken updates with the same offset can write immediately. A partial match across pages can replace an entry early. Prediction still compares the full stored tag. Larger tables retain the original replacement policy.

| RV32IM metric | After shortening fetch | With BTB change |
| --- | ---: | ---: |
| Redirects / idle cycles | 5,379 / 21,516 | 4,796 / 19,184 |
| Conditional / plain JALR / plain JAL misses | 3,034 / 629 / 193 | 2,657 / 433 / 183 |
| Call / return misses | 762 / 761 | 762 / 761 |
| IPC over 42,925 commits | 0.6303 | 0.6526 |
| Longest measured FOC / contact step | 9,828 / 7,957 | 9,453 / 7,605 |
| Nested call test cycles / return misses | 247 / 13 | 227 / 10 |

The 583 fewer redirects account for all 2,332 saved cycles. In `just test-control` both IM and IMF matched the 56 host output words and their respective baseline retirement traces byte for byte. IMF took 12,697 cycles, down from 12,711. The separate nested call test uses `+calls` in [issue_order.sv](../nzea_core/test/issue_order.sv). Protecting the very first fill in an earlier trial increased that test to 251 cycles. [btb_order.sv](../nzea_core/test/btb_order.sv) checks cold fills, repeated targets, collision limits, read-first behavior, reset and cross-page aliases.

| Default Core at 1 GHz | Main path MHz | Setup / hold (ps) | Gating setup / hold (ps) | Cell area vs shortened front end | Setup at 350 / 500 ps input delay (ps) |
| --- | ---: | ---: | ---: | ---: | ---: |
| RV32I | 1033.059 | +32 / +67 | +40 / +95 | 44,814.56 (+1.90%) | +32 / −106 |
| RV32IM | 1021.178 | +21 / +67 | +65 / +73 | 65,299.64 (−0.58%) | −8 / −158 |

Both integer netlists passed the [default pre-layout checks](#reproduction-and-checks) with zero TNS and zero Yosys check problems. Each gained 58 flops. Area includes changes to combinational mapping across the Core. The last column repeats the separate instruction response delay sweep below. RV32IM setup at 350 ps fell from +25 to −8 ps on the path into ID/IS. At 330 ps it passed with +12 ps. Actual Tile input timing and RV32IMF STA remain open.

## Fetch and decode latency

On 2026-12-17 the default CQ4 Core removed the IF/ID register after the instruction response buffer. The comparison starts at `4cccc5ba` with Execute bypass, bimodal 64:4 and no RAS. With an unstalled fetch bus the gap from a mispredicted return to the next instruction entering execution fell from five idle cycles to four. The `+calls` case in [issue_order.sv](../nzea_core/test/issue_order.sv) checks the upper bound on each miss.

| ISA | Issue cycles through MMIO | Control cycles | Main path MHz | Setup / hold (ps) | Gating setup / hold (ps) | Cell area |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| RV32I | 49 → 47 | — | 1047.476 | +45 / +67 | +71 / +95 | 43,978.20 (−0.56%) |
| RV32IM | 90 → 88 | 73,484 → 68,104 | 1025.849 | +25 / +67 | +65 / +73 | 65,679.04 (−1.23%) |

In `just test-control` the RV32IM binary retired the same 42,925 instructions in 7.32% fewer cycles. IPC rose from 0.5841 to 0.6303. The same 5,379 redirects cost 21,516 cycles, down from 26,895. The first instruction reached execution one cycle earlier. Across three [measured steps](#a0-a4-and-a5-matched-control-kernels) after warmup, the longest FOC step fell from 10,625 to 9,828 cycles and the longest contact step from 8,513 to 7,957. RV32IMF fell from 12,753 to 12,711 cycles. Both profiles matched all 56 host output words and their respective baseline commit traces byte for byte.

Both integer Cores passed the [1 GHz pre-layout checks](#reproduction-and-checks) with zero TNS and zero Yosys check problems. The default SDC leaves input arrival times unspecified. With an empty response buffer, instruction inputs can now reach ID/IS through decode in one cycle. Separate STA runs on the same netlists applied `set_input_delay -clock core_clock -max` to every `ibus_resp_*` input. At 350 ps, worst setup slack was +16 ps for RV32I and +25 ps for RV32IM. At 500 ps it was −134 ps and −112 ps. These are sensitivity checks. Tile integration must establish the actual arrival times. RV32IMF timing was outside this run.

## GPR forwarding and issue throughput

On 2026-12-17 the default CQ4 Core passed 1 GHz with multiple outstanding writes to the same GPR. The previous RTL is `b092c157` and A0 is `ba5b4b69`. Each `issue_order` measurement ends at the MMIO finisher's retirement, inclusive. The [timing flow](#reproduction-and-checks) and constraints are unchanged.

| ISA | Commits | Cycles A0 → previous → current | IPC previous → current | Main path MHz | Setup / hold (ps) | Gating setup / hold (ps) | Cell area vs previous |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| RV32I | 15 | 50 → 52 → 49 | 0.2885 → 0.3061 | 1026.581 | +26 / +67 | +49 / +95 | 44,227.40 (−1.99%) |
| RV32IM | 22 | 99 → 93 → 90 | 0.2366 → 0.2444 | 1019.464 | +19 / +67 | +37 / +73 | 66,495.52 (+0.75%) |

Both mapped Cores have zero setup and hold TNS and zero Yosys check problems. The branch unit prepares both possible outcomes while the borrow scan runs. The CQ computes both occupancy changes before push and pop resolve. The analysis uses the H7CL typical corner before layout. The control workload and RV32IMF results below belong to the earlier revision.

Pulse matched all `(next_pc, rd, value, mmio, csr)` retirement samples through the finisher for each ISA. RV32I issued the two `x5` writes at trace cycles 17 and 18 instead of 17 and 35. The dependent `x18` pair issued at 45 and 46 instead of 47 and 49. The testbench cycle counter starts three cycles after the trace clock. To inspect the `+wave` trace, run the following from the repository root.

```bash
target/release/pulse_cli --wave build/ipc/after/trace.vcd eval \
  --event nzea_core/src/middle/isu/issue.pulse tb.dut.middle.isu I \
  --eval 'sample(I.uop_move && I.decoded_bits_rd_index == 5,cycle)' \
  --eval 'sample(I.uop_move && I.decoded_bits_rd_index == 18,cycle)' \
  --eval 'sample(commit && mmio,cycle+1)'
```

The short regressions covered RV32IM with CQ depths 0, 2, 4 and 8, all four integer ISAs at depth 4, and reverse-order responses to two loads targeting one GPR at depths 2, 4 and 8. RV32I and RV32IM also passed memory ordering, delayed ACK, FENCE, branch recovery and interrupt cases. RV32IM passed reset during a long operation.

## Core timing at 1 GHz

On 2026-12-16, the default RV32I and RV32IM Cores passed **1.000 ns** and RV32IMF passed **1.923 ns** (520 MHz). All three had zero setup and hold TNS and zero Yosys check problems. The 2 ns Core results later in this file describe earlier iterations. These runs use Yosys 0.68 and iEDA iSTA on the mapped NzeaCore with the icsprout55 H7CL typical library at 1.2 V, 25 °C. The configuration retains CQ4, Execute bypass, bimodal 64:4 and no RAS. Only the synthesis and STA clock target changes. No new timing exceptions or platform clock changes were used.

### Timing and area

A0 is the pre-refactor tree at `ba5b4b69`. Start is the uncommitted post-refactor RTL saved before this timing work. Each ISA uses the same target across rows. MHz is the main register path estimate from `NzeaCore.rpt`. The two slack columns give setup / hold in ns. Cell area comes from `synth_stat.txt`.

| ISA | Revision | MHz | Cell area | Core slack | Gating slack | Worst register path |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| RV32I | A0 | 913.122 | 42,060.20 | −0.095 / +0.067 | −0.018 / +0.107 | CSR read address[10] → integer src1[5] |
| RV32I | Start | 753.212 | 41,884.64 | −0.328 / +0.067 | −0.215 / +0.106 | integer src2[10] → PHT readTrained |
| RV32I | Final | 1023.522 | 45,123.68 | +0.023 / +0.067 | +0.085 / +0.095 | integer src2[1] → BTB predicted target[3] |
| RV32IM | A0 | 972.064 | 60,642.68 | −0.029 / +0.067 | +0.038 / +0.073 | BTB readPc[19] → instruction bus user[67] |
| RV32IM | Start | 748.057 | 60,404.12 | −0.337 / +0.067 | −0.286 / +0.073 | instruction bus address[3] → BTB readPc[31] |
| RV32IM | Final | 1028.323 | 66,001.88 | +0.028 / +0.067 | +0.046 / +0.073 | integer src1[4] → completion queue count[2] |
| RV32IMF | Start | 412.022 | 93,497.60 | −0.504 / +0.067 | −0.415 / +0.073 | FP operand A[12] → decode input[27] |
| RV32IMF | Final | 522.880 | 96,500.88 | +0.011 / +0.067 | +0.045 / +0.073 | FP toInt.magGeOne → FP result[19] |

Area grew **7.73%, 9.27% and 3.21%** from Start for I, IM and IMF. The integer mapping uses a fanout target of 12 and selective upsizing. The FP Core uses the existing ABC remapping pass. Repeating the measurements with the **final mapping on all revisions** isolates the RTL contribution.

| ISA | A0 MHz / area | Start MHz / area | Final MHz / area |
| --- | ---: | ---: | ---: |
| RV32I | 909.036 / 45,863.16 | 713.146 / 44,231.32 | 1023.522 / 45,123.68 |
| RV32IM | 930.679 / 65,515.24 | 726.034 / 64,183.56 | 1028.323 / 66,001.88 |
| RV32IMF | unavailable | 452.677 / 97,344.80 | 522.880 / 96,500.88 |

The RTL compares the predicted address and aligned MMIO blocks against the sum in parallel with address generation. It preserves the prefix network for PC increments, shortens buffered bus control and removes a redundant CSR bypass from queued issue. Small PHTs register the lookup index and delay the write to preserve read-first behavior. FP conversion and partial products now share work across existing stages. The tests below observed no additional cycles.

### IPC and elapsed time

The issue-order measurement counts rising edges after reset through the MMIO finisher's retirement, inclusive. It excludes the drain and following spin instruction. The control run counts through finisher acceptance as defined by `control.sv`. Times equal cycles divided by MHz. For A0 and Start the calculation uses their estimated maximum frequencies, giving those implementations the benefit of the estimate. For Final it uses the verified targets of 1000 or 520 MHz. The estimates assume identical bus latency in cycles at each frequency.

| Workload | Commits | A0 cycles / IPC / µs | Start cycles / IPC / µs | Final cycles / IPC / µs | Throughput vs A0 |
| --- | ---: | ---: | ---: | ---: | ---: |
| RV32I issue_order | 15 | 50 / 0.3000 / 0.05476 | 52 / 0.2885 / 0.06904 | 52 / 0.2885 / 0.05200 | +5.30% |
| RV32IM issue_order | 22 | 99 / 0.2222 / 0.10185 | 93 / 0.2366 / 0.12432 | 93 / 0.2366 / 0.09300 | +9.51% |
| RV32IM control | 42,925 | 85,044 / 0.5047 / 87.488 | 77,480 / 0.5540 / 103.575 | 77,480 / 0.5540 / 77.480 | +12.92% |
| RV32IMF control | 1,461 | unavailable | 12,787 / 0.1143 / 31.035 | 12,787 / 0.1143 / 24.590 | unavailable |

The December 16 RV32I run took two more cycles than A0. The [December 17 run](#gpr-forwarding-and-issue-throughput) recovered that loss. The two control binaries produced the same 56 words as the host reference. Within each ISA the recorded commit traces matched byte for byte across revisions. IMF control throughput increased 26.21% from Start. The slowest of three measured FOC steps after warmup took 11,188 cycles (11.188 µs) on IM and 1,633 cycles (3.140 µs) on IMF. The corresponding contact steps took at most 9,035 and 1,418 cycles. See the [control kernels](#a0-a4-and-a5-matched-control-kernels) for inputs, compiler settings and measurement boundaries.

These are short, local Core simulations and pre-layout timing estimates. Small positive margins leave routing and corner risk. The results do not establish post-route frequency, power, Tile or FPGA timing, full ISA compliance, external FP difftest or closed-loop deadlines.

### Reproduction and checks

Run commands in the project development shell. The equivalent split flow runs `just dump --flow yosys`, `nu synth/flow/synth.nu` and `nu synth/flow/sta.nu` with the same ISA, target and clock. The final reports are `build/core/yosys/<isa>/synth/{synth_stat.txt,synth_check.txt,NzeaCore.rpt}`. A subsequent STA run replaces these files.

```bash
CLK_FREQ_MHZ=1000 just sta --target core --isa riscv32i
CLK_FREQ_MHZ=1000 just sta --target core --isa riscv32im
CLK_FREQ_MHZ=520 just sta --target core --isa riscv32imf
just test-match nzea_core BackStructuralTest
just test-match nzea_core CoreSimTest
just test-fp32
just test-fp-retire
just test-control
```

The 15 structural tests passed. The four integer suites covered 26 configurations. The aggregate invocation reached its time limit in RV64IM, which passed separately with `mill --no-server nzea_core.test.testOnly "*CoreSimTest" -- nzea_core.CoreSimTest.rv64im`. The FP probe passed 62,336 SoftFloat vectors. The retirement test passed 43 events, four traps and one IRQ in 1,614 cycles. Yosys reports out-of-range selects in the standalone imported HardFloat source. The numerical checks cover RTL simulation only.

The following tests use the default generated RV32I modules. The SAT check proves misprediction agrees with the resolved PC comparison and MMIO agrees with the four default device windows. The PHT test checks 4,096 cycles against a read-first reference, including aliases, collisions and one-edge resets. In the old implementation a pending write could keep one entry trained across a one-edge reset. The new 64-entry table clears all counters. A separate comparison with two-edge resets matched the old table over 4,096 cycles.

```bash
root=$PWD
(
  cd build/core/yosys/riscv32i || exit 1
  yosys -p "read_verilog -sv PrefixAdder*.sv LessThan_width32.sv Bru.sv MemPath.sv $root/nzea_core/test/address_match.sv; prep -top address_match -flatten; opt_clean -purge; sat -verify -prove mismatch 0 -show-inputs"
  iverilog -g2012 -s pht_lookup -o /tmp/nzea-pht.vvp Pht.sv "$root/nzea_core/test/pht_lookup.sv"
  vvp /tmp/nzea-pht.vvp
)
```

The local `build/ghz/` directory contains A0 dumps (`a0-riscv32i`, `a0-riscv32im`), the Start dumps (`start/{i,im,imf}`), original reports (`a0-{i,im}`, `base-riscv32{i,im}`, `base-imf`) and mapping controls (`a0-new-{i,im}`, `maponly-{i,im}`, `newmap-start-f`). Start has no independent Git revision. Preserve those ignored snapshots to repeat that comparison. Generate A0 dumps from the archived revision with `mill --no-server nzea_cli.runMain nzea_cli.Main --target core --isa riscv32i --flow yosys` and its IM equivalent. To measure a saved dump, set the appropriate `CLK_FREQ_MHZ` and run `nu synth/flow/synth.nu "$dump" "$out"` then `nu synth/flow/sta.nu "$out"`. For the original mapping, export `ABC_SCRIPT="+strash;dch;map -B 0.9;topo;stime -c;buffer -c -N 24;upsize -c;dnsize -c;stime,-p;print_stats -m"` before synthesis. Unset it for the mapping controls and final results.

`build/ghz/count.sv` and `count.log` record the six issue runs. The bench uses `issue_order.sv` with `IU=102`, `DU=6`, `HAS_M=0` or `1` and `WORDS` from `build/control/issue-riscv32{i,im}/code.hex`. Count each `resetN && commit` and sample `cycle + 1` on the MMIO commit. For A0 compatibility the bench checks store-tag stability only while ACKs are outstanding and omits redirect probes in unused call/IRQ tests. The normal matrix retains all checks. With drain included the original harness reports 55 / 57 / 57 cycles for I and 104 / 98 / 98 for IM. Raw control outputs and traces are under `build/control/{a0,im,ghz-im,f,ghz-f}/`. Run `A0_RTL=build/ghz/a0-riscv32im just test-control` to include A0.

## Current pipeline

- [Core](../nzea_core/src/Core.scala) exposes instruction and data buses, interrupts, commit and trap traces. [NzeaCore](../nzea_top/src/NzeaCore.scala) owns the simulation bridges. The integer matrix is RV32I, RV32IM, RV64I and RV64IM, with sequential fetch or bimodal prediction and None, Commit or Execute bypass. RV32IMF adds a serialized FP32 path and a retirement trace. These tests do not establish ISA conformance.
- Front decodes the IFU response combinationally into Middle’s ID/IS register. The instruction bus response buffer absorbs backpressure. The IFU sends PC, prediction, fall-through, PHT count and epoch with each request. It increments the current PC in parallel with branch resolution. A redirect changes epoch and drops younger fetch metadata. IDU validates instruction patterns and operation windows against [CorePlan](../nzea_core/src/back/uop/CorePlan.scala) before lowering.
- Middle owns ID/IS, EX/WB and the architectural GPR and CSR files. ISU reads four operands before issue. The execute slot takes priority over the completion queue (CQ). For each nonzero GPR only its youngest queued writer can forward or block a read. A new write hides older offers while preserving every retirement record. A late result can complete a hidden entry without making it visible again. A read waits when the selected producer cannot forward under the configured bypass policy. CSR accesses still wait for older writes to the same CSR.
- Back owns IS/EX and accepts one instruction at a time in program order. With `lsqDepth=0` it holds the slot until completion. A power of two of at least two builds the CQ for **all** instructions. A full CQ can replace a retiring head in the same cycle. Only the oldest completed entry can retire.
- In queued M configurations, MUL and DIV reserve a CQ slot at launch. MUL can start every cycle and returns three edges after acceptance. DIV retains its operands. A coincident MUL wins the shared result port; DIV holds its result and refuses a new start until served. A retirement flush kills both units and pending results. I-only designs omit both units; blocking designs omit the tagged result port.

## Recovery and memory ordering

[BRU](../nzea_core/src/back/int/Bru.scala) resolves once at the first execute cycle. JALR clears bit zero after addition. A misprediction clears the fetch buffer and ID/IS. The IFU suppresses a response on the redirect cycle and rejects stale epochs thereafter. The branch and all older CQ entries remain live, even when the queue is full. WB never redirects the same branch again. Timer interrupts and MRET redirect at retirement, outrank a simultaneous branch and also cancel IS/EX, CQ and long arithmetic. The architectural next PC is retained for interrupt EPC and tracing. Bimodal training is registered at resolution, not retirement; a later interrupt can still squash a trained instruction.

[MemPath](../nzea_core/src/back/mem/MemPath.scala) separates six-bit bus identity from CQ identity. Load tags 0–31 remain owned until the actual response, including after a squash. The next occupied tag stalls allocation rather than aliasing it. Store tag 32 cannot complete a load. Stores and MMIO wait for older CQ entries to leave; a pending MRET blocks all new requests. A store may retire at request acceptance. Every LiteBusRW transaction must receive exactly one response echoing its `user` and `id`, including stores on a bare Core. [DCache](../nzea_cache/src/DCache.scala) forwards actual downstream write acknowledgements and preserves a stalled load response. At 32 outstanding stores the Core stops issuing writes. Neither store credits nor load ownership are released on a flush. FENCE blocks younger issue until all earlier data responses arrive; it does not wait for physical device activity.

## Return prediction

`just dump --target core --isa riscv32im --flow yosys --bpu bimodal:64:16+ras:8` selects the [RAS](../nzea_core/src/front/ifu/bp/Ras.scala). Tile accepts the same override. Defaults remain `bimodal:64:4` without a stack. With a stack, a BTB pop bit shares its tag's read-first timing. Only a tagged pop with a nonempty stack overrides the ordinary prediction. An empty stack falls back to bimodal prediction. A full push replaces the oldest entry.

JAL/JALR writing `x1` or `x5` push the fall-through. JALR with a link base different from `rd` pops first, including coroutine transfers between link registers. The stack changes on the registered resolution event, not fetch. A normal redirect retains it; a retirement redirect clears it, including a simultaneous update. This avoids speculative checkpoints but cannot always predict a very short callee or consecutive returns in time. Simulation counters split resolutions and misses by conditional, plain JAL, plain JALR, call, return and coroutine.

## Local verification (2026-12-16)

`NZEA_FULL_MATRIX=1 just test nzea_core` passed 48 configurations (four ISAs × depths 0/4 × three bypass levels × two prediction modes), plus RV32IM at depths 2 and 8 and twelve predictor cases (62 total). The latter compare 64:16 with and without RAS(8) and exercise blocking RAS(1/3) on both XLENs. `ras_order.sv` checks wrap, overflow, underflow, replacement and clear priority against a reference stack. `ras_hints.S` checks JALR hints and `branch_irq.S` interrupts a live stack. [CoreSimTest](../nzea_core/test/src/CoreSimTest.scala) assembles ISA-specific ELF programs and uses Icarus on generated RTL. Selected configurations add focused checks for full CQ replacement, stale loads across tag wrap, coincident MUL/DIV results, cancellation, one-cycle reset and a vectored interrupt racing a jump.

`fence_order.S` holds off acknowledgements until 32 stores are outstanding, then checks a 33rd write and two loads separated by fences. RV32IM passed in 152 cycles with the test bus and 167 with the generated Tile DCache inserted. In `mem_order.S` an IRQ at cycle 160 and MRET at 169 leave a store outstanding; the last ACK arrives at 189 and FENCE retires at 192. `just test nzea_cache` checks hit/ACK arbitration, stalls, misses and uncached reads.

The `issue_order.S` testbench totals below include five cycles after the measurement boundary used for IPC. All runs use depth 4, Execute bypass and Bimodal(64, 4).

| ISA | Original | Tagged M units | Early redirect | Same-edge GPR reuse | Youngest GPR writer |
| --- | ---: | ---: | ---: | ---: | ---: |
| RV32I | 55 | 62 | 60 | 57 | 54 |
| RV32IM | 104 | 103 | 101 | 98 | 95 |
| RV64I | 58 | 64 | 62 | 60 | 56 |
| RV64IM | 138 | 137 | 135 | 132 | 129 |

The last column retains the same store and MMIO irrevocability checks. See [GPR forwarding and issue throughput](#gpr-forwarding-and-issue-throughput) for the trace comparison.

`ras_calls.S`, RV32IM, depth 4, Execute bypass, unstalled instruction bus, 16 calls and 16 returns. Cells show **misses / lost execute cycles** from resolution to the next correct-path instruction (excluding the two endpoints). The original trace excludes younger wrong-path instructions. Only the last two rows isolate the RAS.

| Predictor | Call | Return | Conditional | Cycles |
| --- | ---: | ---: | ---: | ---: |
| Original 64:4, WB redirect | 10 / 70 | 13 / 91 | 3 / 21 | 326 |
| Early redirect 64:4 | 10 / 50 | 13 / 65 | 3 / 15 | 274 |
| Early redirect 64:16 | 6 / 30 | 10 / 50 | 3 / 15 | 239 |
| Early redirect 64:16 + RAS(8) | 6 / 30 | 2 / 10 | 3 / 15 | 199 |

`just sta --target core --isa riscv32im`, 2 ns constraint, icsprout55 H7CL typical corner:

| Design | Cell area | Setup slack (ns) | Hold slack (ns) |
| --- | ---: | ---: | ---: |
| Original | 60642.68 | 0.971 | 0.067 |
| Tagged M units | 60411.68 | 0.871 | 0.067 |
| Early redirect, parallel PC increment | 60409.44 | 0.662 | 0.067 |
| Store credits and FENCE | 60439.40 | 0.675 | 0.067 |
| Same-edge GPR reuse, default 64:4 | 60404.12 | 0.663 | 0.067 |
| 64:16 before same-edge GPR reuse | 66305.68 | 0.636 | 0.067 |
| 64:16 + RAS(8) before same-edge GPR reuse | 68631.64 | 0.614 | 0.067 |

For the matched predictor experiment, dump with `--bpu bimodal:64:16+ras:8 --outDir build/ras/on`, then run `nu synth/flow/synth.nu build/ras/on` and `nu synth/flow/sta.nu build/ras/on/synth`. Use `bimodal:64:16` and `build/ras/off` for the control.

Early redirect trades setup margin for fewer recovery cycles. See the matched control kernels below for the workload comparison. No power measurements are available.

`just sta --target tile` (RV32I) before → after write acknowledgements: whole-Tile area 1323047.56 → 1324051.36, core setup slack +0.175 → +0.324 ns, core hold +0.067 ns and RAM setup/hold +1.250/−0.205 ns. After same-edge reuse, area is 1323778.64 and core setup/hold is +0.232/+0.067 ns. The SRAM data-input hold violation persists (TNS −96.893 → −96.806 ns); the Tile is **not** timing-clean. Inspect `build/core/yosys/riscv32im/synth/NzeaCore.rpt`, `build/tile/yosys/riscv32i/synth/NzeaTile.rpt` and `synth_stat.txt` in each report directory.

## Roadmap measurements

### A0–A4 integer execution

The working tree is based on `ba5b4b699b5afa2b09e774b19e8d347ea3ad67db`. The original A0 dump predates the uncommitted pipeline changes. Preserve `build/a0/rv32im` for comparisons. `build/a0/core-matrix.log` and `build/a0/a1-matrix.log` record the initial matrix and the plan migration. The 62-case matrix above predates the optional F path. The final CQ4 runs checked the actual `.text` words of all four `issue_order` ELFs, including four M instructions only on IM, ADDW only on RV64 and no compressed words. They reproduced 57, 98, 60 and 132 cycles respectively. Per-ISA ELF hashes and logs are in `build/control/issue-riscv*/`.

`just test-match nzea_core ConfigTest` passed 11 tests and `just test-match nzea_core DecodeTest` passed 15. CorePlan resolves the ISA-specific op windows and unit timings. CompletionPlan rejects illegal depths and sizes the ring tags and forwarding columns. The decode checks reject overlap and missing implementations. Generated I/IM designs omit the F unit and trace, I omits MUL/DIV, and depth zero omits the CQ. The original and current RV32IM `Idu.sv` files are byte-identical (SHA-256 `2256af0d917d11aa0e0c8a7b85244a584c5bd00be9bc4ba5d7985346bf3ea3ba`).

The A2 tests above require one response per accepted write as well as per read. The external subject shims and remu DPI bridge use `BusDpiDevice` for this contract. Bare Core integrations must also echo user and id. The remu RV32IM `microbench [test]` run passed all ten cases with `backend=nzea difftest=remu`. A full `robot_ik` run was stopped at tick 400 of 1100 and contributes no result.

`long_result.sv` launches three consecutive multiplies (II 1), checks a held DIV losing arbitration and exercises kills. The A3 limiting path runs from a registered partial product row to the product register (`build/a3/NzeaCore.rpt`). With early recovery and same-edge reuse the critical path moved to the fetch address and BTB read PC (`build/ghz/base-riscv32im/NzeaCore.rpt` at 1 ns). See the area and slack table above.

### A0, A4 and A5 matched control kernels

`just test-control` builds both ISAs and compares the emitted output words against a host build. `A0_RTL=build/a0/rv32im CONTROL_RAS=1 just test-control` includes the saved WB-redirect Core and three predictor variants. Omit `A0_RTL` when the archived dump is unavailable. Logs, disassembly, hashes, execute and commit traces, raw windows and floor(log2(cycles)) histograms are under `build/control/` and `summary.json`. Verilator drives the Yosys Core with separate one-cycle instruction and data responses, no caches, the existing two-entry fetch skid buffer, CQ4 and Execute bypass. Timing uses accepted writes to the BenchTimer start and stop addresses. Each simulation has a five-second wall limit.

[step.cpp](../nzea_core/test/control/step.cpp) uses four inputs from the historical FOC loop and four fixed tool positions for the robot contact, sensor lag and displacement calculation. The first step of each kernel warms up the machine. The FOC window omits input generation and checksum. Both builds retain the FOC square root iteration and use 14 Newton iterations for the contact radius in place of the robot library square root. This sample excludes IK, world simulation and physical I/O. Its cycle counts have different boundaries from the historical whole programs.

Clang 21.1.8 uses `-O2 -ffp-contract=off -ffreestanding -fno-exceptions -fno-rtti -mno-relax`, with rust-lld and the project shell's RV32IM compiler builtins. The host uses g++ with contraction off. All 56 output words matched bit for bit in all six runs. The RV32IM runs have identical 42,925-row traces including 1,428 M instructions. Trace fields are next PC, GPR destination and effective data, MMIO and qualified CSR writes, from reset to finisher acceptance. RV32IMF retired 1,461 instructions including 1,080 F instructions. These are local comparisons with no remu difftest.

| Artifact | SHA-256 |
| --- | --- |
| RV32IM / ilp32 ELF | `786c4a4120b7494ea4ecde690e8838d5b26f7caa0bcfa85c87bbe78611c27a3e` |
| RV32IMF / ilp32f ELF | `5d163844eb161d426427c603a5161fddd0d2fd5e23fad42f046151372b20a7c3` |
| All five IM traces | `768cb680e829f471f9ae2d385778765767d96b84ed4fa6b9242336907e9ab22e` |

| Core and predictor | FOC cycles after warmup | Contact cycles after warmup | Whole run cycles |
| --- | --- | --- | ---: |
| A0 IM 64/4 | 12168, 12359, 12356 | 8836, 9293, 9732 | 85044 |
| IM 64/4 | 10979, 11188, 11183 | 8186, 8628, 9035 | 77480 |
| IM 64/16 | 10409, 10568, 10603 | 7811, 8223, 8595 | 73425 |
| IM 64/16 + RAS8 | 10264, 10448, 10483 | 7751, 8173, 8520 | 72561 |
| IM 128/16 + RAS8 | 10269, 10453, 10493 | 7766, 8168, 8510 | 72591 |
| IMF 64/4 | 1631, 1633, 1631 | 1365, 1365, 1418 | 12787 |

Whole-run branch losses pair each retired instruction with its first execute cycle and count intervening cycles before its correct successor executes. The cells give misses / intervening cycles. No coroutine occurred in this sample. The larger PHT added 30 cycles in total. Keep the original defaults.

| IM predictor | Conditional | Plain JAL | Plain JALR | Call | Return |
| --- | ---: | ---: | ---: | ---: | ---: |
| A0 64/4 | 3031 / 21278 | 193 / 1351 | 629 / 4403 | 762 / 5381 | 761 / 5347 |
| 64/4 | 3034 / 15170 | 193 / 965 | 629 / 3145 | 762 / 3810 | 761 / 3805 |
| 64/16 | 2440 / 12200 | 167 / 835 | 438 / 2190 | 762 / 3810 | 761 / 3805 |
| 64/16 + RAS8 | 2440 / 12200 | 167 / 835 | 438 / 2190 | 762 / 3810 | 588 / 2940 |
| 128/16 + RAS8 | 2448 / 12240 | 164 / 820 | 439 / 2195 | 762 / 3810 | 588 / 2940 |

### A5 floating point

`nzea_core/test/fp32/check.nu` has a standalone HardFloat probe with SoftFloat comparison. The recorded run passed 62,336 vectors and synthesized through the repository Yosys flow. The current standalone probe in `build/fp32/synth/` uses the classic mapping. Its area is 19,709.76 and setup/hold slack is −0.070/+0.072 ns at 2 ns (482.989 MHz equivalent). The earlier staged probe had area 19,950 and slack −0.324/+0.078 ns at 2 ns. Keep two other runs separate. The earlier registered implementation (`registered.rpt` and `registered-stat.txt`) has area 18,095 and setup slack −3.911 ns. The alternate mapping (`remap/`) has area 22,554.28 and slack −0.193/+0.081 ns at 2 ns. A standalone CVFPU probe used official `openhwfoundation/cvfpu` develop commit `e02e0ad8d9871d0ac3ba032151d9049141a2ea27` with `common_cells` 1.40.0. It provides the `RV32F` feature set, selectable `TH32` divider and valid/ready interface. The project Yosys 0.68 flow rejects `fpnew_pkg.sv` at line 50 (`unexpected '['`), before elaboration. This candidate therefore fails the current synthesis-flow gate. The probe and dependency were kept in `/tmp`.

`just test-fp32` uses SHA-256 pinned Berkeley HardFloat Release 1 and SoftFloat 3e. The generator caches the archives under `build/fp32/` and extracts them in a temporary directory. The probe tests five rounding modes, exceptional values, subnormals, conversions, comparisons, fused operations, stalled returns and cancellation. Only the imported vendor source has Verilator width diagnostics disabled.

The RV32IMF front end adds 26 decode rows. [FpIssue](../nzea_core/src/back/fp/FpIssue.sv) waits for older instructions to retire and holds one reservation through writeback. Arithmetic, FLW/FSW and FP CSR accesses share this serialization point. Only retirement updates the 32 × 32 FPR file, FCSR, accrued flags and FS dirty state. GPR x0 stays hardwired and FPR f0 is writable. The FP trace reports the destination, write enable, data, post-retirement FCSR and dirty event. Disabled FS and reserved rounding modes take a synchronous illegal-instruction trap.

`just test-fp-retire` checks 43 ordered FP events, four illegal-instruction traps, wrong-path suppression and a timer interrupt coincident with FDIV retirement. The handler reads f25 before MRET and the resumed code reads accumulated flags. The ELF (`5ac269087aa55cb3aed56a86bd710ad8c80698e001802d3db8d7f0dfb3e091f1`) took 1,614 cycles on the cacheless TCM Tile with CQ4 and 1,613 with depth zero and 64/16 + RAS8. The Verilator Core with counters also passed lint. External F difftest support was not assumed.

Before the [Core timing work](#core-timing-at-1-ghz), the integrated RV32IMF Core occupied 93,497.60 area units. At 2 ns, setup/hold slack was −0.427/+0.067 ns with the worst path from FP operand A bit 12 to encoded result bit 27. At the assumed 50 MHz the slowest measured IMF FOC calculation takes 32.66 µs. It leaves 867 cycles of the illustrative 20 kHz period before I/O and scheduling costs.

### A6 local memory experiment

Run `just test-tcm` in the development shell. The Yosys-shape RV32I Tile at working tree base `ba5b4b69` uses 50 MHz, CQ4, execute bypass, bimodal 64/4 and synchronous platform RAM with its clock tied to the core. Results are from Icarus with self-checks, without difftest. The script archives disassembly, ELF hashes and per-mode logs under `build/tcm/{check,direct}/`. The assembly builder uses Clang with `-march=rv32i -mabi=ilp32 -mno-relax` and rust-lld. The same step ELF (`ea0696f94b354fd6e9d1d941f7d9302b3e511d91eeb75bd81c3034fe3ba33198`) runs in every placement.

`--tcm true` adds two unified, single-port, byte-writable banks. ITCM covers [0x20000000, 0x20008000) and DTCM covers [0x20008000, 0x2000c000). Both masters can access either bank via round-robin arbitration. Each bank accepts one request per available response slot, with a registered response and echoed tag. Reset invalidates the response and leaves storage untouched. Software copies code from boot RAM, initializes data, drains writes with FENCE and enters a previously unfetched destination. Live code patching and FENCE.I are outside this test. Local windows use the uncached single-beat path and never allocate refill lines. The cache controllers still impose overhead. UART and I2C windows conservatively carry the read-side-effect attribute. Both device classes are MMIO in the trace.

Each step calls a copied loop with three dependent read/increment/write groups and a fence. Data advances from 7 to 61 over nine calls. The table separates the first call from the following eight BenchTimer windows. Bins are floor(log2(cycles)). Conflicts count cycles of simultaneous I/D requests to ITCM across all nine windows.

| Caches | Code / data | First | Min | Max | Sum | Bin counts | Conflicts |
| --- | --- | ---: | ---: | ---: | ---: | --- | ---: |
| Default | RAM / RAM | 283 | 55 | 75 | 466 | 5×7, 6×1 | 0 |
| Default | ITCM / DTCM | 155 | 113 | 123 | 914 | 6×8 | 0 |
| Default | ITCM / ITCM | 155 | 113 | 123 | 914 | 6×8 | 0 |
| Off | RAM / RAM | 231 | 220 | 231 | 1771 | 7×8 | 0 |
| Off | ITCM / DTCM | 62 | 48 | 62 | 398 | 5×8 | 0 |
| Off | ITCM / ITCM | 64 | 49 | 64 | 407 | 5×7, 6×1 | 72 |

The first call includes cold instruction fetch. The data word was initialized before timing. These measurements use the platform RAM model and do not bound DDR interference. The best warm cache hit path beats the uncached single-beat path with caches enabled. Keep TCM opt-in. The IM and IMF control ELFs have 29,280 and 2,200 bytes of text, 1,028 and 1,116 bytes of read-only data, and 48 bytes of initialized data each. IM also has 744 bytes of unwind tables. The deepest observed stack stores were 132 and 60 bytes below the initial stack pointer. These small programs fit the proposed banks. They do not establish the maximum stack or full application footprint.

For the cacheless Tile, run `nu synth/flow/synth.nu --target tile build/tcm/direct` and `nu synth/flow/sta.nu --target tile build/tcm/direct/synth` after the test. The resulting `synth_stat.txt` and `NzeaTile.rpt` give area 1025037.38 including six 8192 × 32 SRAM macros, four for platform RAM and one for each local bank. Half of the DTCM macro is unused. Core setup/hold slack is −0.917/−0.199 ns at 2 ns. The limiting setup path runs from DTCM Q[16] to a crossbar response register. RAM slack is +1.250/−0.205 ns. Cached TCM synthesis reached the 60-second limit during ABC and yielded no timing result. Neither the area difference from the cached baseline nor the timing difference isolates TCM cost.

### A7 interrupt response

The same recipe runs `tcm_irq.S` (SHA-256 `dfb9e942d611810bdc7754bc19e3b473a5d0df3d692de81c98efa4dce85ba930`). Each run arms eight CLINT interrupts 38 through 45 ticks after reading mtime at 10 MHz. A load loop supplies interference. The monitor checks cause, handler address, increment, MRET destination and completion count. Times run from the rising MTIP edge to retirement of the indicated instruction. Resume counts cycles after MRET to the next normal retirement.

| Caches | Code / data | Trap | First handler | MRET | Resume | Same-bank request cycles |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Default | RAM / RAM | 0–18 | 10–42 | 20–75 | 9–13 | 0 |
| Default | ITCM / DTCM | 0–14 | 31–45 | 55–69 | 32–41 | 0 |
| Default | ITCM / ITCM | 0–14 | 31–45 | 55–69 | 32–41 | 0 |
| Off | RAM / RAM | 0–29 | 23–54 | 56–87 | 22–41 | 0 |
| Off | ITCM / DTCM | 0–2 | 10–13 | 17–20 | 10–13 | 0 |
| Off | ITCM / ITCM | 0–3 | 10–14 | 17–21 | 10–13 | 223 |

All 48 events returned. These are observations, with no WCET guarantee.

### A7 control-device traffic

`just test-arm-io` runs two single-frame traces with the generated Verilator Tile, actual 400 kHz I2C masters, CLINT and DTCM. The 50 MHz RV32I configuration has both caches off and fetches from bridge RAM. The fixture supplies deterministic range and waypoint words at the DPI boundary and checks every address, data word, byte mask and count. The program follows the register sequence in remu's `robot_arm/src/main.rs` and embedded HAL. It copies every eighth range to a target to check the data path. It omits perception, IK, telemetry and MuJoCo world simulation. The ELF hash is `ed9112c74710013ba5ddbf914738928fdc5c6c9917a91dbe3be5e89955de7d98`. Logs are in `build/tcm/arm/arm_io-{0,8}.log`.

| Waypoints | SEQ request to COMMIT | First range sample to COMMIT | Last range sample to COMMIT | Margin at 16 ms | Misses |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 608236 | 588034 | 67559 | +191764 | 0/1 |
| 8 | 813364 | 588034 | 67559 | −13364 | 1/1 |

The application defines `TICK_MS = 16` in `remu_app/bins/robot_arm/src/main.rs`. At 50 MHz that allows 800,000 cycles per frame. The controller reads 64 ranges from the default scan model and publishes seven joint targets plus a gripper target followed by ARM COMMIT. The model refreshes the scan on demand after a commit. No motor PWM latch is exposed by this device contract.

Sample is the scan DPI read at the I2C turnaround. The first range load retired 4,630 cycles after sampling. Its first DTCM reload for output retired at +525,146 cycles after collecting the full scan. Output is the ARM COMMIT write at the far end. The measured interval starts at the first accepted motion SEQ request. A timer event during that read took 7,774 cycles to trap and 7,795 to first handler retirement in both cases. An irrevocable transfer defers the interrupt. The 8-point case already exceeds the period by 267.28 µs. The 0-point headroom excludes control computation. External response stalls, clock-domain delays, interrupts at other phases and application execution still have no proven bound.

The original combinational I2C read invoked the DPI function 125 times during one address ACK. This could relatch a motion command inside a single frame. A registered call one edge before the data phase reduced this to one call per transaction. The replay rejects repeated reads.

## 基线测量（2026-09-29）

- riscv32i / icsprout55 H7CL tt / 2 ns 约束：面积 21164.64，最差路径 **1.136 ns**（IS 拍自己的 `pc+4` 键：
  `dec.pc → +4 → isex_pc_plus4`；提交 `next_pc` 那端 1.137 ns 紧随其后，锥只剩 op 译码 → BRU 目标基址 mux →
  分支目标加法器），等价 ~848 MHz，slack 0.820 ns；riscv64i：面积 42317.52，最差路径 1.323 ns
  （~730 MHz 等价，slack 0.630 ns）。flop 数 1732（32i）/ 3342（64i）：位总数不变，多出的两个是
  `pc_plus4[1:0] ≡ pc[1:0]` 的合并在寄存器载荷重组后没再被 yosys 合并（两个重复 DFF）。
- 逐点对照（同一流程复测，riscv32i 最差路径）：1.190（重构前）→ 1.205（流水级显式化）→ 1.137（`pc_plus4`）
  → 1.128（ISU 抽取）→ **1.136**（两级寄存器归 Middle）；riscv64i：1.285 → 1.427 → 1.410 → 1.321 → **1.323**。
  各步 ±0.1 ns 量级的跳变都是 yosys-sta 对（逻辑等价的）网表做的映射/驱动选择差异，不是逻辑变化。
- IPC（microbench `test`）：riscv32im 0.3412 / riscv32i 0.3711 / riscv64im 0.3332（差异来自相邻依赖对多等一拍）。
  确定性探针 `nzea_core/test/asm/branch_loop.S`（32 迭代的 taken 回边 + 一次 load/store）：463 拍 / 167 条 /
  ipc 0.3607，改动前后逐拍一致。
- difftest：remu `--platform nzea --sim-opt target=core`，microbench `test` 10/10（32i / 32im / 64im），
  CSR 读写汇编回归 32im / 64im 通过。
- 前递网络（2026-09-30）：`Commit` 档 32i 1.154 ns（~837 MHz）/ 64i 1.353 ns（~715 MHz），面积 21105.28 / 41964.72，
  与重构前的差在 ±0.03 ns 映射噪声带内；`Execute` 档 32i 1.211 ns（~797 MHz）/ 64i 1.450 ns（~669 MHz），面积
  21268.80 / 42276.36，微基准 IPC 0.3429（与内联实现逐拍一致，difftest 全过）。
- 源清单 + 读单元（2026-09-30，同日）：源的集合改为档位前缀的 `Seq[ForwardSource]`（`forwardRead` 归约），`Arf` 去写穿透，
  `Isu` 的读与等待拆到 `OperandRead` 单元（`Isu` 只剩 uop 组装）。`Commit` 档 32i 1.134 ns（~851 MHz）/ 64i 1.336 ns
  （~724 MHz），面积 21044.52 / 41833.96（较上一步 -0.3%）；`Execute` 档微基准 IPC 0.3429，difftest 全过；
  `branch_loop` 与基线逐拍一致（463/167/0.3607）。
- 预测随取指（2026-09-30，同日）：`pc_plus4` 退役，改由取指产出 `next_pc`（`IbusUser` = {pc, next_pc, epoch}，请求携带、
  响应回送；`Isu` 的 `pc+4` 加法器下线）。行为逐拍不变：`dep_chain` 138/133（Execute + 弹性桥基线的同值）、
  `branch_loop` 391/167 与改动前网表逐拍一致（用旧网表 .so 复跑核对；此前记录的 463 是弹性取指桥落地之前的值），
  microbench `test` 32im 0.4142 / 64im 0.4100，difftest 全过。STA：32i 最差 1.181 ns（取指回路 `pc → +4 → mux → pc`，
  别名到 `ibus_req_bits_addr` 端口寄存器；上一步的最差键是 IS 拍 `pc+4` 1.156，已随加法器消失），面积 21535.08（+0.57%）；
  64i 最差 1.359 ns（`src_b/c` 1.415 → 1.359），面积 43078.28（+1.54%）；flop 32i 1732 → 1796（+64，均为 ifid/idis
  携带 `next_pc`）。
