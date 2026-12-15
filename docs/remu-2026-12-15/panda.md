# R2–R4 · Panda tracking and command delay

[Work queue](README.md) · [MuJoCo source audit](../mujoco-2026-12-15/README.md)

**First deliverable:** a finite, repeatable `robot_arm` run that separates IK error from simulated tracking error. **Second deliverable:** replay the same commands with a known delay and prove when the plant first sees them. These are proposed changes in remu, not features already implemented. Start from `9a03ffd74a0487143d0e797ec0629ae12fae85a6` or check the current equivalents of the paths below.

## What to preserve

The current app solves for seven Panda joint targets, drives the gripper separately and uses a range scan for avoidance. `ArmCore::commit` sets `ctrl`, calls `mj_step` repeatedly and publishes the simulated state. The viewer is not the physics engine. Keep the default interactive path, the existing position actuators and IK warm start. Do not feed torque into position channels. Do not change `robot_ik`, the RTL or the global scheduler for this task.

| remu path | Boundary |
|---|---|
| `remu_app/bins/robot_arm/src/main.rs` | `Controller::step`, `publish`, `telemetry`, `Motion::advance`, `armview_alive` exit condition. `self.q` is the IK solution, not the plant state. |
| `remu_app/hal/remu_hal_{embedded,host}/src/arm.rs` | Existing `read_qpos`, `read_time`, `read_timestep`, `set_steps`, `set_target`, `commit`. No new MMIO register needed for position tracking. |
| `remu_state/src/bus/device/arm.rs` | `REG_QPOS`, `REG_TIME`, `REG_COMMIT` and auxiliary window creation. Removing the guest exit check alone does not guarantee a display-free run. |
| `remu_state/mujoco/src/sim/arm_core.rs` | Simulation state, `set_ctrl`, stepping and snapshot publication. The viewer reads snapshots; do not read rendered frames for measurements. |
| `nix/mujoco.nix`, `remu_app/bins/robot_arm/Cargo.toml` | Pin the Menagerie revision and record the resolved scene and model timestep. |

## R2 · Finite replay

1. Add an opt-in finite replay path independent of UI commands. Use a recorded, nonstationary waypoint sequence from the existing demo, stored with frame, units and provenance. Freeze obstacles and gripper schedule. Keep the same controller, scan, `TICK_MS` and IK iteration budget in all trials. End at a fixed tick, not when the solver declares success. A host-side test using the existing session is enough for the first plot; label its backend honestly.
2. Read the initial `qpos` and `read_time()` before the first commit. Check the mapping of the seven named hinge joints, excluding finger coordinates. The controller's `HOME` key is not proof of the simulator's reset pose. Record initialization and a common settling interval separately from the measured motion.
**Acceptance:** run twice without manual input. Record the same waypoint IDs, tick count, initial pose and simulation timestamps within a stated tolerance. Verify the reference moves. If the viewer blocks guest replay, use a finite host-session test and identify the backend. Stop here before adding measurement or delay changes.

## R3 · Measure tracking

1. At each sample capture the incoming state, task reference, solver residual and new `q_cmd`. After commit capture the outgoing simulation time and `q_meas`. Keep the two timestamps. Compute the same tool point in the same frame using `ARM.tip_pos` on each joint vector. If available, cross-check against a matching MuJoCo site, not the wrist origin. Do not replace the IK seed with measured angles in this experiment.
2. Keep logging and extra FK outside timed controller code; prefer buffered host traces over per-tick UART printing. Record the remu revision, backend, scene revision, timestep, steps per tick, input identifier, warm-up and recording interval. Document one finite reproduction command in the remu dev shell. Do not present a host run as RTL latency.

### Trace and definitions

A CSV or equivalent structured trace is sufficient. Use a monotonic tick and command ID. Record `t_sample`, `t_end`, `x_ref`, `q_cmd`, `q_meas_before`, `q_meas_after`, and solver status. Expand vectors into ordered components with units (seconds, radians, metres). Record `applied_id` separately from `issued_id`. If multiple commands apply inside one tick, keep a separate application event log.

- Solver residual: `norm(x_ref[k] - FK(q_cmd[k]))` at issue.
- Tracking error: `norm(x_ref[k] - FK(q_meas_before[k]))` at the same sample time, using the same reference convention in every run. For end-of-step plots use the reference at `t_end`, not the following tick's command by accident.
- Servo error: applied target minus measured joint state, not the newest queued target minus state.
- Report the number of valid samples, RMS and maximum tool error in mm over the same motion window. Mark infeasible IK points and retain them in the trace. Do not silently discard bad samples.

**Acceptance:** a repeat run from identical initial conditions reproduces command IDs, timestamps and joint states within a documented tolerance. Check `t_end - t_sample` against `steps × timestep` allowing for readback precision. During motion, demonstrate with one timestamp how the measured pose was obtained. An unchanged target must not be mistaken for a measured pose. Save the raw trace, run metadata, and one reference/command/measured plot. Stop here if time is short.

## R4 · Isolate command delay

Use the exact command sequence from R3 as input to a second playback. This is an **open-loop command replay through closed-loop position servos**, not a CPU-in-the-loop measurement. Start with zero delay and one whole controller tick. A previous-command buffer is enough: use a documented initial hold target, then apply command `k` in interval `k+1` for the delayed run. Keep the same number and size of physics steps and the same reference clock; never sleep the host or slow the viewer to emulate latency.

**Acceptance:** the zero-delay run reproduces the baseline for the same commands. The delayed trace shows the previous command held until its release and no early application. Show a command transition with issue and apply timestamps. Compare RMS and peak errors at equal physical times without shifting curves to remove the delay. A small or zero difference is a valid result after checking that the trajectory moves and the requested delay actually occurred.

## After the review

- Recompute commands from sensor samples. Schedule readiness at `sample time + measured cycles / feasible clock + non-overlapping I/O delay`; apply at the next allowed latch. Advance physics under the old input until then. Define tie ordering, late command policy and event rounding. Log sample, ready, apply and deadline separately. Check convergence with a smaller step before claiming sub-tick effects.
- A coordinator, not the viewer or the number of guest commits, must ultimately own physical time. Start with one RTL node and scripted peers. A MIPS estimate is not a cycle measurement.
- Torque-driven impedance, collision-enabled fixtures and current-loop electrical dynamics are separate follow-ups. Interactive obstacle capsules currently have both collision masks disabled. The software force result in `robot_ik` is not a MuJoCo force reading.

No board work or changes to nzea are required for R2–R4.
