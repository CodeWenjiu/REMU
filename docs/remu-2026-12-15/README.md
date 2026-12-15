# remu work queue · Dec 18 review

This queue supersedes the previous MuJoCo handoff. Start with **R1 only**. Work in the remu repository, follow its local rules, and return evidence after each task. No nzea source changes, board runs or Git writes are required. Baseline: remu `9a03ffd74a0487143d0e797ec0629ae12fae85a6`. Record the actual revision and any local changes; recheck commands against the current remu README if it differs.

## Checkpoints

- [ ] **R1 · Dec 15 · Verify existing communication.** Run both checks below before proposing changes. Return the two logs or the first reproducible failure for each path.
- [ ] **R2 · Dec 16 · Replay a moving Panda path.** Follow [panda.md](panda.md), R2. Return a finite invocation, recorded input, initial state and repeatability check. Does not depend on R1 passing.
- [ ] **R3 · Dec 16 · Measure tracking.** Requires R2. Return the timestamped state trace, reference/command/measured plot, RMS and peak tool error. This is the main result for the review.
- [ ] **R4 · Dec 17 morning · Inject one tick of delay.** Optional, requires R3. Reuse exactly the same commands. Return the zero-delay control, delayed trace, one verified transition and same-window comparison. This is not measured RTL latency.

Stop experiments at noon Dec 17. If R3 is blocked, do not substitute an IK residual for plant error. Return R1 evidence and the blocker. If R4 is incomplete, report R3 alone. Preserve the default interactive demo throughout.

## R1 · No implementation required initially

Run separately from the remu root using its own dev environment, with a bounded timeout. The built-in remu backend is sufficient. These commands are from the remu README at the baseline revision; they have not been run for this handoff.

```sh
nix develop --command bash -c 'just run-app comm_test app-args=mailbox:tx target=riscv32i comm_test app-args=mailbox:rx target=riscv32im --batch'
```

Require exit status zero, both `mailbox tx PASS` and `mailbox rx PASS`, and exactly three received words in order: `0xc0de0001`, `0xc0de0002`, `0xc0de0003`. The interrupt handler prints the words; a zero sentinel ends the test without comparing the payload. Save the per-node ISA configuration.

```sh
nix develop --command bash -c 'just run-app comm_test app-args=i2c:tx comm_test app-args=i2c:rx --batch'
```

Require exit status zero, both `i2c tx PASS` and `i2c rx PASS`, and bytes `de ad be ef` in receiver order. The two masters exchange data through a shared register target at `0x48`, not a direct peer-to-peer wire. See `remu_app/bins/comm_test/src/main.rs` for both checks. Buffered UART output is not a cross-node timeline. Neither test establishes deterministic delivery, physical bus latency or multiple RTL instances.

## Return to the report owner

For each task return: ID, pass/fail/blocked, exact revision and command, backend/ISA, input and units, exit status, artifact paths and one sentence on the result's limits. Keep raw logs and structured traces in remu until the owner collects them. A screenshot alone is not sufficient. Report failed checks as failures, not missing data. The [review plan](../plan.md) owns the slides and archived-data analysis.

## After the review, not part of R1–R4

1. **Timed control:** drive one RTL node with scripted peers, timestamp sample/ready/latch, hold the prior input while computing and check step-size convergence. See [timing and plant boundaries](panda.md).
2. **Distributed time:** establish message causality, reproducible delivery order and virtual clock ownership before expanding to multiple RTL instances. Address process-global DPI isolation separately. Compare with Renode's time domains before choosing a scheduler.
3. **Physical fidelity:** independently validate a torque-driven single joint, then Panda impedance and collision-enabled contact. Add a separate electrical motor model only if the chosen workload is the current loop. Do not treat the existing software spring or range-only obstacles as contact measurements.
