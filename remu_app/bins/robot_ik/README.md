# robot_ik

Peg insertion on the bare-metal core: the SERL `franka_env` task with its
`serl_franka_controllers` Cartesian impedance law, a three-axis contact force,
and an admittance loop. Built to measure the controller's cycles per 1 kHz
control period.

- Scenario and parameters: `rail-berkeley/serl_franka_controllers` and
  `rail-berkeley/serl` (`serl_robot_infra/franka_env/envs/peg_env/config.py`).
- Controller: full port of `cartesian_impedance_controller.cpp` — per-axis
  error clipping, integral term, gain and command filtering, joint-1 nullspace
  scaling, torque-rate saturation. Gravity and Coriolis come from an in-tree
  recursive Newton-Euler pass instead of libfranka's model.
- Force: a stand-in for Franka's `K_F_ext_hat_K` / `tcp_force` — a geometric
  peg-in-hole contact model behind a first-order sensor lag.
- Plant: a resolved-rate position servo. The force loop closes through the
  admittance shifting the commanded pose, not through the torque output.

Results, caveats and the comparison with the other variants live in
`nzea/report/2026-11-27/robot_ik-2026-11-25/`.

## Build and run

From the remu dev shell:

```nu
just build-app robot_ik riscv32im
target/release/remu_tui ...[
  --node 'elf=target/app/riscv32im-unknown-none-elf/release/remu_app_robot_ik,isa=riscv32im,platform=cosim,sim-opt=target=core,sim-opt=watchdog=10'
  --batch --startup '{' continue '}' and stat json stat.json
]
```

`TICKS`, `ADMITTANCE`, `SERVO_GAIN` and the contact parameters are constants at
the top of `src/main.rs`; the contact geometry lives in `src/force.rs`.

## Output

Startup prints the IK residuals for `RESET_POSE` and `TARGET_POSE`. Every 100
cycles it prints the torque norm, the sensed force and the admittance shift;
the run ends with a summary line carrying the checksum. The platform
`BenchTimer` measures `controller.update()` only — the plant and the force
model run outside the window.
