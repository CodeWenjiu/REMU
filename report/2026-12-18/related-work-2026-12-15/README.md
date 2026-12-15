# Controller options and prior work · 2026-12-15

## Domestic sourcing

The team identifies **F28P650** at the motor and **AM2434** at the main controller. The exact joint part suffix, firmware, protocols and procurement constraints are still open. These are vendor capabilities, not measured properties of the lab arm.

| Role | TI reference | Domestic functional candidate | Migration question |
|---|---|---|---|
| Joint | [F28P650DK](https://www.ti.com/product/TMS320F28P650DK): two 200 MHz C28x CPUs, CLA, TMU, two 16-bit ADCs, HRPWM and EtherCAT subordinate controller | [HPM6E80 servo drive](https://www.hpmicro.com/industry-applications/industrial/41): dual 600 MHz RISC-V, hardware current loop, four 16-bit ADCs, encoder interfaces and EtherCAT. Vendor demonstrates a 100–750 W servo with a 17-bit absolute encoder. | Match simultaneous sampling, effective resolution, encoder protocol, PWM update timing, fault handling and thermal constraints. C28x/CLA firmware is not binary portable. |
| Joint without an integrated EtherCAT requirement | Check whether the existing board actually uses its EtherCAT block. | [HPM6P81 peripheral list](https://github.com/hpmicro/hpm_sdk/blob/main/soc/HPM6P00/HPM6P81/soc_modules.list) vs. [HPM6E80](https://github.com/hpmicro/hpm_sdk/blob/main/soc/HPM6E00/HPM6E80/soc_modules.list): check VSC/CLC and the absence of an integrated ESC on the 6P part. | Consider for CAN-FD or a separate ESC, not as a like-for-like EtherCAT replacement. |
| Main controller | [AM2434](https://www.ti.com/product/AM2434): four Cortex-R5F cores up to 800 MHz, M4F, TCM and two PRU-ICSSG subsystems | [HPM6750 PLC implementation](https://www.hpmicro.com/industry-applications/industrial/27): dual 816 MHz RISC-V, dual GbE, EtherCAT main device. [Separate HPM6800EVK motor-control example](https://github.com/hpmicro/hpm_apps/blob/main/apps/ecat_master_motor_control/README_zh.md). | Determine whether PRU firmware, FSI, synchronized I/O, protocol licensing or safety certification is required. Measure communication jitter while also running the real motion workload. |

The strongest joint evidence is a [published HPM6E robot servo project](https://github.com/hpmicro/hpm_apps/blob/main/apps/robot_server3.0/README_zh.md) using a Damiao DM-J6006-2EC, 24 V input, up to 13 A, EtherCAT and CiA402 CSP/CSV. It is a separate design from the industrial drive above. Neither is the lab board. A subordinate ESC does not implement the main-device role; compare [main-device software](https://github.com/hpmicro/hpm_apps/blob/main/apps/ethercat_master/README_zh.md) separately.

This supports a board/firmware redesign study, not a drop-in replacement or a claim of a wholly domestic supply chain. The HPM6E80 example explicitly mentions Beckhoff licensing. Nominal MHz, ADC bits and PWM resolution alone do not establish loop latency, measurement accuracy or energy savings.

## Does every joint need a CPU?

No. Separate the need for local feedback from the need to execute arbitrary software at every sample.

- [ADI TMC4671](https://www.analog.com/en/products/tmc4671.html) implements the servo control functions in hardware. This is a counterexample to a mandatory local general-purpose CPU, not a CPU-free robot.
- [HPM SDK FOC example](https://github.com/hpmicro/hpm_sdk/blob/main/samples/motor_ctrl/bldc_foc/README_zh.rst) supports software and hardware current loops. A zero CPU timer reading for an offloaded loop does **not** mean zero sample-to-PWM latency.
- [TI TIDA-010948](https://www.ti.com/tool/TIDA-010948) demonstrates another partition: one R5F on an AM243x executes six FOC loops in a 62.5 µs cycle in a two-device reference design. It is not the lab topology or a 20 kHz result.

Use autonomous sampling, encoder capture and PWM latching as the timing boundary. Compare software, arithmetic instructions and a configurable Clarke/Park → PI/limiting → inverse Park → SVPWM datapath. Keep mode changes, identification, compensation and diagnostics programmable where needed. Charge any centralized design for link delay, synchronization and extra main-controller work. Application-level changes need not change the current law.

## What could replace remu?

| Work | Demonstrated overlap | Boundary relevant here |
|---|---|---|
| [RoSÉ, ISCA 2023](https://people.eecs.berkeley.edu/~ysshao/assets/papers/RoSE_ISCA_2023.pdf) · [code](https://github.com/ucb-bar/RoSE) · [configs](https://github.com/ucb-bar/RoSE/blob/main/soc/src/main/scala/RoSEConfigs.scala) | FireSim RTL + AirSim UAV closed loop; Rocket/BOOM and Gemmini. Table 3 reports 125/85 ms respectively for ResNet14. Fig. 16 studies synchronization granularity and trajectory divergence. | Closest architectural precedent. High-level compute with SimpleFlight below it, not the distributed servo problem. No complete per-configuration ASIC power/area comparison identified in this paper. |
| [Accelerated-TinyMPC](https://arxiv.org/html/2410.12142v4) §§5.1–5.4 | RTL performance and ASAP7 post-synthesis area; fabricated Cygnus SoC connected to PyBullet over UART with power measurements. | Distinguish the RTL sweep from the physical-chip closed-loop experiments. Do not attribute measured chip power to every synthesized design. |
| [MEbots](https://arxiv.org/html/2505.16682v1) | MESSY/GVSoC + Webots, timed execution and system-level energy models including motors and battery. | Useful for energy accounting; processor model is an ISS-based virtual platform, not a new synthesized CPU RTL per candidate. |
| [Renode](https://renode.io/) · [time framework](https://github.com/renode/renode-docs/blob/master/source/advanced/time_framework.md) · [HDL integration](https://github.com/renode/renode-docs/blob/master/source/advanced/co-simulating-with-an-hdl-simulator.md) | Multi-machine virtual time, time domains and synchronization quanta, Verilator/DPI integration. | Strong alternative for orchestration. A MIPS-configured CPU is not a measured RTL latency trace. Evaluate adapter effort rather than rebuilding the scheduler on principle. |

**Research hypothesis, not a novelty claim:** under identical disturbances and timing rules, can one identify the least costly distributed controller that still meets task tolerances? Compare the same RTL configuration's timing-constrained frequency, measured cycles, area and activity-based energy with its physical tracking and contact outcomes. A pluggable backend, a viewer, and even an RTL/robot closed loop are not novel on their own.

## Local boundary

Read-only review of `remu` at `9a03ffd74a0487143d0e797ec0629ae12fae85a6`, after the [previous report](../../2026-12-04/main.typ). Paths below are relative to that repository.

- `README.md`, `remu_cli/src/boot/mod.rs:72–76`: Rust ISA, Spike and nzea/Verilator can be selected per node. A process-global DPI channel still limits a process to **one** nzea node; it can coexist with ISA nodes.
- `remu_state/src/bus/resources/{mailbox,i2c}.rs`, `remu_app/bins/comm_test/src/main.rs`: shared FIFO and transaction-level I²C exist now. A mutex and transaction ownership do not define wire delay or a deterministic inter-node delivery timestamp.
- `remu_harness/src/lib.rs`: threaded execution is not evidence of a common virtual-time scheduler. Validate message order and delivery times on repeated runs; do not use host thread scheduling as simulated time.
- A 1 ms global barrier from the earlier proposal cannot by itself resolve an event inside a 50 µs loop. Local stepping is safe only up to the next possible external dependency. See the [timing experiment](../mujoco-2026-12-15/README.md).
