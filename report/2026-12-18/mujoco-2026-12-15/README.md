# MuJoCo: what actually closes the loop? · 2026-12-15

Source audit only, no new simulation run. Paths are relative to `remu` at `9a03ffd74a0487143d0e797ec0629ae12fae85a6`. The [previous force experiment](../../2026-12-04/robot_ik-2026-11-25/README.md) and the interactive arm are different programs.

## Three distinct paths

| Path | What drives the next state? | What feeds back? |
|---|---|---|
| `robot_arm` | The guest writes joint targets and a gripper command. MuJoCo integrates the articulated Panda with position servos. | Model-level servo feedback and simulated range scans used for obstacle avoidance. The app's IK seed, self-filter geometry and displayed tip estimate use the solved `self.q`, not measured joint angles. |
| `robot_ik` | A software resolved-rate position servo moves toward a force-adjusted reference. | Geometric contact and sensor lag affect the command. Computed impedance torques enter statistics, not the plant. No MuJoCo contact measurement here. |
| [FOC port](../../2026-12-04/foc-2026-11-23/foc.cpp) | Current samples are generated before timing. | PI state evolves, but the PWM result goes to a checksum, not back through a motor model. |

## Evidence in the interactive path

1. `remu_app/bins/robot_arm/Cargo.toml` selects the Menagerie [scene](https://github.com/google-deepmind/mujoco_menagerie/blob/62ab00f2bc44f6f20c1c9b7a13f3fb1dd41a4e35/franka_emika_panda/scene.xml) pinned by `nix/mujoco.nix`. In [panda.xml](https://github.com/google-deepmind/mujoco_menagerie/blob/62ab00f2bc44f6f20c1c9b7a13f3fb1dd41a4e35/franka_emika_panda/panda.xml), actuator 1 has gain 4500 and affine bias `0 -4500 -450`. Before limits its output is `4500 × (ctrl − q) − 450 × dq` for the unit joint transmission. `ctrl` is a target angle, not torque. The gripper has a different transmission and scale.
2. `remu_app/bins/robot_arm/src/main.rs:123–125,158–215` sets a nominal 16 ms tick, reads a scan, solves IK, writes targets and commits. `remu_state/src/bus/device/arm.rs:99–131` dispatches the commit to `ArmCore` and exposes `REG_QPOS` and `REG_TIME` for readback.
3. `remu_state/mujoco/src/sim/arm_core.rs:104–136` writes `ctrl`, steps the session repeatedly and publishes `qpos` and `qvel` separately to a snapshot. `engine/session/mod.rs:131–132` and `engine/ffi/api.rs` bind the step to **`mj_step`**. This is dynamics, not replaying poses. The viewer consumes snapshots; the current guest nevertheless exits when the monitor closes.
4. `remu_state/mujoco/src/sim/scan.rs` casts rays into that world. `engine/model.rs::inject_obstacles` sets `contype=0` and `conaffinity=0` on interactive capsules. They can affect perception but are excluded from ordinary dynamic contact pairing. Avoiding one is not a contact-force test.
5. `remu_app/hal/remu_hal_embedded/src/arm.rs` already offers `read_qpos` and `read_time`. Velocity exists in the engine snapshot but not in this arm MMIO map. `robot_arm` reports the solver residual and `FK(self.q)`. Those are not measured tracking error. Check the first measured pose against the controller's `HOME` key; model reset and selecting a named keyframe are different operations.
6. `remu_app/bins/robot_ik/src/main.rs:138–196` updates `q` through `servo_step` before evaluating `controller.update`. The reported force peak belongs to this software plant. The timed region brackets the controller, not the complete sensing/actuation path.

## First experiment: separate solving from tracking

Replay one fixed waypoint sequence from the same initial state with no interactive edits. Record timestamps, reference pose, `q_cmd`, measured `qpos`, scan sequence and solver residual. Match the seven arm joints by name, exclude fingers and use the same end-effector frame. Log the state **before** submitting a command and **after** advancing; do not pair a new command with an old state without timestamps.

- Solver error: `norm(x_ref − FK(q_cmd))`. Is the requested pose reachable by the proposed joint configuration?
- Servo error: `q_cmd − q_meas`. Does the physical model follow that configuration?
- Task error: `norm(x_ref(t) − FK(q_meas(t)))`. Does the tool reach the desired position at the right time? Cross-check FK against a MuJoCo tool site with matching frame conventions.

Plot reference, commanded and measured motion together. Report RMS and peak tracking error, overshoot and settling time with a declared tolerance. Repeat under a scripted payload change or external disturbance. A state perturbation can change tracking even if the IK residual stays small. Keep the solver warm start separate from measured state; first observe, then compare a feedback variant.

## Second experiment: make a late command matter

Current physics advance per commit is `steps × model timestep`, not elapsed CPU cycles. The guest uses `mtime` for pacing, but a late commit does not automatically integrate the old command over the extra time. For the documented Panda 2 ms step, a nominal 16 ms tick means eight steps. Read the actual model timestep at runtime. This grid cannot resolve a 1 ms controller or a 50 µs current loop.

1. Give one coordinator ownership of virtual time. Separate physics integration, controller releases, sensor availability, actuator latching and display refresh. The viewer must not set the physics rate.
2. At sample time, timestamp the state. Schedule command readiness from measured RTL cycles divided by a timing-supported frequency plus non-overlapping I/O delays. Apply at the next permitted actuator latch. Hold the previous input until then; never apply the new command retroactively. Explicitly define what happens to stale outputs and missed releases.
3. First compare zero extra delay, a known one-period delay and a repeatable jitter trace with the same reference and disturbance. Check that the delayed run holds the old input until its timestamp. Log sample, ready and apply times, command age, deadline misses and tracking error. Only then substitute measured CPU timing. ISA backends need explicit timing models.
4. Use a physics step that resolves the events of interest. Quantify event rounding, halve the step and check metric convergence. Verify identical event order across repeated runs and with rendering decoupled. A coarse global barrier alone cannot prove causality.

## Third experiment: torque and contact

Start with a single hinge of known inertia before the full Panda. Verify torque direction, transmission ratio, saturation and gravity against a simple reference. For torque control, replace the relevant position servos with explicitly calibrated torque actuators; do not feed newton-metres into the stock position channels or leave a hidden position servo in parallel. Distinguish scalar actuator force from generalized joint torque (`qfrc_actuator`).

Next feed simulated position and velocity into the impedance controller, route its torques to the simulated joints and use collision-enabled peg/fixture geometry. Distinguish a wrist force/torque sensor (load transmitted between bodies, including inertial and gravity effects) from individual contact forces. Align frames, signs, timestamps and bias before comparison. Compare free motion, contact onset, peak force, insertion depth and successful completion. Do not reuse the old spring-model force as ground truth.

MuJoCo supplies mechanical dynamics, not an automatic three-phase electrical plant. For FOC, first use a separate motor/current model with sampled voltage, current feedback and rotor state; couple average joint torque to MuJoCo and return speed/angle with the correct gearing. Validate each rate separately before coupling them. No switching model is required to test high-level command delay.

## References

- [Simulation loop and integration](https://mujoco.readthedocs.io/en/stable/programming/simulation.html): control before stepping, simulation vs. rendering, split-step restrictions.
- [Actuation and contact dynamics](https://mujoco.readthedocs.io/en/stable/computation/): transmission and generalized forces.
- [MJCF reference](https://mujoco.readthedocs.io/en/stable/XMLreference.html): `option/timestep`, `geom` collision masks, `actuator/general`, `motor`, `position`, `sensor/force` and `sensor/torque`.
