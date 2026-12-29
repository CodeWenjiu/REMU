# Dec 18 review · delivery plan

As of Dec 15. **Minimum:** show what changed since Dec 4, demonstrate a cross-node data path, and quantify why mean cycles alone do not specify a deadline. **Target:** add a Panda tracking plot. **Stretch:** one controlled delay comparison. Work below is planned unless explicitly marked verified.

## Evidence already available

### Implementation since the previous review

The [Dec 4 deck](../2026-12-04/main.typ) stopped at remu `54f77c5`: concurrent nodes, no message transport. The following changes are already in remu, not new nzea RTL:

| remu commits, Dec 9 | Change | Evidence to present |
|---|---|---|
| `f7fa517`, `7a11ee6` | Shared mailbox FIFO and receive interrupt in the HAL | Ordered receiver words and interrupt path |
| `2c183b7`, `ffef57b`, `ed6425f` | Per-node target/backend/options, independent app builds, invocation docs | Different ISA targets in one invocation |
| `bbd11c3`, `9a03ffd` | Shared I²C register target, MMIO masters and unified `comm_test` | Byte-for-byte cross-node readback via a shared target |

Reproduce the scope in remu with `git --no-pager log --oneline 54f77c5..9a03ffd` and `git --no-pager diff --shortstat 54f77c5..9a03ffd`: 7 commits, 70 files, +2,750/−1,005 lines including refactors and docs. This is scope, not a test result. The two paths demonstrate functionality, not bus timing, multi-RTL support or deterministic delivery.

### New analysis of archived measurements

Recomputed Dec 15 from the [Dec 4 raw data](../2026-12-04/robot_ik-2026-11-25/README.md). No new RTL runs. For each JSON, use `stat_bench_timer_{steps,sum,min,max}`. Mean = sum / steps; excess = 100 × (max / mean − 1), computed before rounding. All timings are cycles in the original timed region.

| Workload / source | Windows | Min | Mean | Observed max | Max above mean |
|---|---:|---:|---:|---:|---:|
| [IK](../2026-12-04/robot_ik-2026-11-25/stat-ik.json) | 255 | 810,837 | 931,155.80 | 1,102,310 | 18.38% |
| [Simplified impedance](../2026-12-04/robot_ik-2026-11-25/stat-impedance.json) | 999 | 838,669 | 843,425.17 | 847,138 | 0.44% |
| [SERL](../2026-12-04/robot_ik-2026-11-25/stat-serl.json) | 1,199 | 830,088 | 858,976.85 | 868,780 | 1.14% |
| [SERL + force detection](../2026-12-04/robot_ik-2026-11-25/stat-serl-force.json) | 1,099 | 830,439 | 861,193.56 | 868,377 | 0.83% |
| [SERL + force feedback](../2026-12-04/robot_ik-2026-11-25/stat-serl-closed.json) | 1,099 | 832,508 | 862,257.79 | 868,529 | 0.73% |

At the previous report's **assumed** 50 MHz and 16 ms IK period, the budget is 800,000 cycles. Even the recorded minimum exceeds it: all 255 measured windows exceeded that hypothetical budget. Meeting the observed maximum alone would require 1,102,310 / 0.016 ≈ 68.89 MHz before other overhead. Neither number is a measured chip frequency. The SERL target is 1 ms, not 16 ms. These workloads have different inputs, sample counts and timed regions: do not infer a causal improvement, p99, hard WCET or mechanical tracking from these aggregates. The FOC port has one aggregate window, not an iteration distribution.

## Execution order

### Tue Dec 15 — secure the engineering demo

Start with R1 in the [remu work queue](remu-2026-12-15/README.md). Bring back sender and receiver evidence for Mailbox and I²C, or the exact failing check. Ask the arm team for the actual link, update periods and a firmware or trajectory sample. Do not block on those answers.

### Wed Dec 16 — one measured trajectory

Complete R2–R3 in the [remu work queue](remu-2026-12-15/README.md). Replay a recorded moving path twice. Preserve the input, initial pose, model revision, timestamps, raw joint readback and source of each curve. First plot the reference, FK of the IK solution and FK of the measured pose on a common time axis. Then report RMS and peak tool error. The aim is to distinguish a solved command from achieved motion, not to force a large difference.

**Cutoff:** if the full guest replay is blocked by the viewer, use a finite host-session test and label it as such. If no trustworthy measured state is available by end of day, stop the delay work. Keep the communication evidence and archived timing analysis independent of this dependency.

### Thu Dec 17 — compare, then freeze

Only if R3 passes, run R4 at zero and one tick of injected delay. Show one timestamped command transition to verify the delay before comparing errors. Label it injected, not RTL-derived. Freeze experiments at noon; if R4 fails, present R3 and the failed check. Store logs/plots under topic directories dated by actual collection, not the meeting date.

Prepare `main.typ` in the week root using [the previous deck](../2026-12-04/main.typ). Suggested order: cover → node communication → measured timing range → commanded vs. measured motion → delay if validated → domestic servo and CPU partition → RoSÉ/Renode comparison → decisions. Keep one primary figure or trace per result. Use [the survey](related-work-2026-12-15/README.md) as backup, not a substitute for data. Compile and inspect the PDF before the meeting.

### Fri Dec 18 — report and ask for a decision

Use saved artifacts rather than a live build. Distinguish code delivered, tests actually run, reanalysis, and proposals. Ask whether to prioritize a timed joint controller or the main controller and which deadline to validate. Defer multi-RTL scheduling, torque/contact, electrical FOC, new CPU features and full PPA until after this review.
