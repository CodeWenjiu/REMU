# 2026-12-18 · Research notes

Prepared 2026-12-15 for W50–W51 (Dec 7–18). Follow-up to the [Dec 4 guidance](../2026-12-04/guide.md). These are working notes, not new benchmark results.

**Question:** What is the smallest programmable controller that meets a joint's deadlines and tracking requirements, and which tasks can leave the CPU entirely?

- [Dec 18 delivery plan](plan.md): implementation evidence, archived timing analysis, daily checkpoints and fallback.
- [remu work queue](remu-2026-12-15/README.md): communication checks, Panda tracking, controlled delay and follow-ups. Start here for implementation.
- [Commercial alternatives and prior work](related-work-2026-12-15/README.md): domestic procurement vs. custom silicon, hardware-only control, and the closest alternatives to remu.
- [MuJoCo audit and experiments](mujoco-2026-12-15/README.md): what is simulated, what feeds back, and how to test whether processor latency matters.

## Decisions to bring to the meeting

1. Treat determinism, latency, area and energy as design objectives. Do not add out-of-order execution by default. In-order dual issue is a candidate for improving IPC, not a commitment. Narrowing the core is acceptable if the application still meets deadlines.
2. Domestic vendors already demonstrate joint servos and motion controllers. The lab's choice of TI does not show that a domestic implementation is impossible. Neither the original selection rationale nor drop-in compatibility is established.
3. A local general-purpose CPU is optional for fixed servo laws. Compare programmable and fixed-function designs, including the cost of any work displaced to the main controller.
4. RTL-driven robot simulation has prior art. Evaluate whether a distributed controller's **measured execution time and implementation cost** change the best design under a fixed control-quality constraint. Do not claim novelty from combining RTL and a robot viewer.

## Baselines, not lab specifications

| Workload | Evidence from the previous report | What it does not establish |
|---|---|---|
| [ODrive-derived FOC](../2026-12-04/foc-2026-11-23/README.md) | RV32IM software float, 25,122,090 cycles over 2,000 iterations, mean 12,561 cycles (rounded). At an assumed 50 MHz: 251.22 µs vs. 2,500 cycles for a proposed 20 kHz period (50 µs), a 5.02× gap. | No ADC, interrupt, communication or PWM latch time. Precomputed currents; no motor plant. The aggregate window is not a worst-case bound or a C2000 comparison. |
| [SERL-derived insertion](../2026-12-04/robot_ik-2026-11-25/README.md) | 862,258 mean cycles for the controller in the force-feedback variant; 1 ms target. In the **simplified** impedance profile, null-space projection and RNEA account for 38.0% and 32.4%. | Neither a torque-driven MuJoCo result nor the lab controller firmware. The seven-joint Panda workload is not the lab's proposed six-node topology. |

The [FOC port](../2026-12-04/foc-2026-11-23/foc.cpp) uses interpolated trigonometric tables and eight software Newton iterations for square root. Measure stage costs before picking an accelerator. Six independent cores can increase throughput without fixing a single axis that misses its deadline.

## Comparison plan

| Candidate | Question |
|---|---|
| RV32IM, software float → fixed point | How much cost is numerical representation rather than microarchitecture? |
| In-order single vs. dual issue, same arithmetic | Does extra issue width still win after frequency, area and energy are included? |
| Small core + FPU vs. selected instructions | Does a reusable arithmetic unit suffice without hardwiring the loop? |
| Small core + autonomous current-loop peripheral | How much interrupt and scheduling jitter can be removed? |
| Fixed servo datapath, no local CPU | Which parameter, calibration, communication and mode changes must move upstream? |

Start with the existing software baseline and fixed point. Replay identical inputs, including saturation and sector boundaries; compare current errors, integrator state, PWM outputs and invalid cases against a higher-precision reference. Then check closed-loop tracking under the same load. A checksum alone is not an accuracy criterion.

For each design record the RTL revision, firmware and compiler flags, memory configuration, technology, clock constraint, timing slack and mapped area including accelerators and memory. Compare at a common feasible clock first, then at each design's timing-supported clock. [Current STA](../../synth/flow/sta.nu) stops after timing; power is not measured. Add a consistent workload activity window and library assumptions before reporting estimated power or joules per control period, including idle time. Separate processor energy from motor energy.

Measure sample-to-effective-output latency, not just compute cycles. Record percentiles, observed maximum, jitter and missed deadlines under competing traffic. Do not label a sampled maximum WCET. Reject designs that violate timing or control tolerances before ranking area and energy.

## Facts still needed from the arm team

- Exact F28P650 suffix, schematics, axis/board count, motor and encoder types, and access to firmware or timestamped traces.
- Physical link, protocol and master/subordinate roles. Which CLA, TMU, PRU, FSI or safety features are actually used?
- Sampling phase, PWM update boundary, current/velocity/position periods, tolerable jitter, tracking and force limits. Is 20 kHz representative?
- What runs on AM2434: communication, interpolation, kinematics, dynamics, or something else? Do not assign vision and planning to it without evidence.
- Does domestic sourcing mean vendor, licensed IP, fabrication and packaging, or all of them? What limits board changes and firmware migration?

## Next evidence to collect

1. Plot commanded vs. simulated motion on the same trajectory. Separate IK residual from tracking error.
2. Compare immediate vs. delayed command application with a scripted disturbance and fixed initial state. Check convergence before introducing RTL timing.
3. Profile FOC by stage and compare fixed point. Use the measured bottleneck to select the next hardware experiment.
4. Start with one timed RTL joint and a scripted peer. Require repeatable event traces before expanding to multiple controller nodes.
