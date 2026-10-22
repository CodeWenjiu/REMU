# Handoff: robot_arm waypoints, armview, and the nzea tile aperture

Snapshot at `fe7a0d7`.

## Committed state

- `9ba754d feat(motion): drive the arm from armview waypoints`
  - `MotionHost` mailbox (`remu_state/mujoco/src/sim/flow/motion.rs`)
  - `motion` MMIO device at `0x8C00_0000` (`remu_state/src/bus/device/motion.rs`)
  - embedded MMIO and host in-process HAL backends
  - armview: commanded-path drawing, right-click add/remove, Ctrl+drag with an
    X/Y/Z axis gizmo
- `fe7a0d7 refactor(robot_arm): follow waypoint commands and hold at home`
  - the app follows waypoints at 0.12 m/s and reports status through the device
  - the built-in arc demo is gone; without a command the target stays at `home`
  - `main.rs` is split into `main` / `Controller` / `Motion` / `Scan`

## Current behavior

Armview gestures:

| Gesture | Action |
| --- | --- |
| left drag | orbit camera |
| wheel | zoom |
| right click empty space | add a waypoint at the picked surface (or the focal plane) |
| right click a waypoint | remove it |
| hover a waypoint | show its world-axis gizmo (X red, Y green, Z blue) |
| Ctrl + left drag a gizmo arrow | move only along that world axis |
| Ctrl + left drag the waypoint | move in the camera plane; Shift constrains to the ground plane |

`robot_arm` starts at the model's `home` keyframe and holds until the `motion`
device delivers points. The IK/avoidance loop is in `remu_app/libs/kinematics`;
the joint chain is generated from the MJCF at build time by
`remu_app/bins/robot_arm/mjcf`.

Key files:

- `remu_state/mujoco/src/render/view.rs` — scene, path drawing, cursor ray,
  waypoint picking, axis gizmo
- `remu_state/mujoco/src/window/arm_window.rs` — input state machine
  (`DragAxis::{Screen, World}`, hover)
- `remu_state/mujoco/src/window/armview.rs` — window/GL wrapper
- `remu_state/mujoco/ui/armview.slint` — side panel
- `remu_state/src/bus/device/{motion,arm,scan}.rs`, `configs/devices/world.conf`
- `remu_app/bins/robot_arm/src/{main,perceive}.rs`
- `remu_app/libs/kinematics`

## Uncommitted changes

- `docs/handoff.md` — this file.
- `configs/devices/{display,arm,scan,world}.conf` — a header note that all addon
  bases live in `0x8800_0000..0x9000_0000`.

## Open task: nzea tile aperture

Problem: remu's addon addresses are dynamic, but the nzea `tile` target only
decodes its built-in devices (`ram`, `uart16550`, `finisher`, `clint`).
`LiteBusCrossbar` answers a decode miss with zero immediately, so an addon
access is silent (read 0 / dropped write), not an error. `core` works because
it sends MMIO straight to the DPI bridge.

Current addon windows (all inside the proposed aperture):

| Device | Base | Window |
| --- | --- | --- |
| display | `0x8800_0000` | 28 B |
| mouse | `0x8800_1000` | 12 B |
| keyboard | `0x8800_2000` | 28 B |
| display framebuffer (memory) | `0x8900_0000` | 16 MiB |
| arm | `0x8A00_0000` | `0x68` B |
| scan | `0x8B00_0000` | `0x120` B |
| motion | `0x8C00_0000` | `0x70` B |

Proposal (to be taken to the nzea maintainers separately; it is not kept in this
repo): one `SlaveKind.Mmio` DPI passthrough window
`0x8800_0000..0x9000_0000` (128 MiB), backed by the existing `BusDpiDevice`.
The nzea change is small:

- `DeviceKind.Dpi` in `nzea_device/src/Device.scala` (`slaveKind = Mmio`, no
  pins, `instantiate` → `BusDpiDevice`);
- `DeviceSpec("remu", AddrRange(0x8800_0000, 0x0800_0000), DeviceKind.Dpi)` in
  the `RtlFlow.Verilator` inventory only (`nzea_tile/src/NzeaTile.scala`); never
  in `RtlFlow.Yosys` — DPI does not synthesise;
- `NzeaTileElaborateTest`: add `remu` to the device list, add `0x8800_0000` to
  `mmioRanges`, add `BusDpiDevice` to the module list.

Status and constraints:

- The proposal has **not** been accepted or implemented by nzea. **Do not modify
  `../nzea` without explicit approval.**
- remu deliberately does **not** enforce the aperture in `Bus::new` or with
  compile-time asserts: that would leak a backend-specific constraint into the
  shared bus and duplicate constants in the bare-metal HAL. It is a convention
  (config comments + review).
- Next step: nzea review, then implement `DeviceKind.Dpi` and the window on the
  nzea side; no remu code change is expected.

## Working rules

- Run everything inside the dev shell:
  `REQUIRE_FLAKE=1 direnv exec . sh -c '...'`.
- `just build-app <app> <isa>`, `just run-app ...`.
- A remu run must use `--batch` and a startup containing `continue`:
  `just run-app robot_arm riscv32i -- --batch --startup '{ continue }'`.
  The first run after a core change recompiles the stack: give it 180 s, not 45.
- Host run: `just run-app robot_arm riscv32i --platform host` (no `--batch`).
- Do not commit without explicit permission.
- Modules go through `remu_macro::mod_prv!/mod_pub!`; no bare `mod`.
- Validate with
  `cargo test -p remu_state -p remu_state_mujoco -p remu_hal_host`,
  `cargo clippy -p remu_state_mujoco -p remu_hal_host --all-targets`, and both
  remu/host e2e runs.
- 3D gestures cannot be clicked automatically; ask the user to verify visually.
  An offscreen BMP can be captured with
  `REMU_ARMVIEW_SHOT=/tmp/x.bmp cargo test -p remu_state_mujoco armview_demo -- --ignored --nocapture`.

## Pitfalls

- `tile` decode miss = zero, never a bus error; the aperture is the only way an
  addon is reachable there.
- `runtime.rs` caches `libnzea.so` by `(target, isa)` plus a Scala-source hash;
  changing the nzea RTL or a per-run device list triggers a minutes-long rebuild.
- MuJoCo picks with the average of its two eye cameras; the cursor ray in
  `render/view.rs` does the same (the test asserts it matches `mjv_select`).
- The `motion` mailbox has one command, up to 8 points; publishing replaces the
  whole path and resets its status to `PENDING`.
- The e2e now shows the arm holding at `home` (`tip=[0.554 0.000 0.625]`,
  `obs=0`) — that is expected, not a stalled demo.
