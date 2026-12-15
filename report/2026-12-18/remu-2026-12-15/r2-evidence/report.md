# R2 · Panda 有限轨迹回放验收报告

**结论：通过。** 两个独立进程在没有显示服务和人工输入的情况下各执行 475 个控制周期，均以退出码 `0` 结束。排除 Nix、Cargo 和 xtask 的构建与启动信息后，两次应用输出逐行相同。参考目标依次经过 4 个路径点，累计移动约 0.682580 m。这里的距离是**参考目标**的路径长度，不是机械臂实际走过的距离。

## 复现与证据

从 `remu` 根目录执行。以下命令与验收运行相同，仅将输出重定向到 `target/`，避免覆盖原始记录。每次回放的主机端超时上限为 240 秒。

```sh
nix develop -c env -u DISPLAY -u WAYLAND_DISPLAY -u REMU_ARM_MODEL just run-app robot_arm app-args=replay --platform host > target/r2-run1.log 2>&1
nix develop -c env -u DISPLAY -u WAYLAND_DISPLAY -u REMU_ARM_MODEL just run-app robot_arm app-args=replay --platform host > target/r2-run2.log 2>&1
nix develop -c python3 docs/remu-2026-12-15/r2-evidence/verify.py target/r2-run1.log target/r2-run2.log
```

- [录制日志](record.log) · [路径输入](../../../remu_app/bins/robot_arm/waypoints.csv) · [回放一](run1.log) · [回放二](run2.log) · [核对脚本](verify.py)
- 两份回放日志均保留了标准输出和标准错误。从 `tick,phase,waypoint_id,...` 表头起为 CSV。`t_sample_s` 和 `t_end_s` 是调用控制器前后读取的 MuJoCo 仿真时间。`x_ref_m`、`y_ref_m`、`z_ref_m` 是该周期实际交给 IK 的参考点，不是仿真关节读数。
- 两次运行均逐行比较应用输出，初始关节角、稳定阶段结束时的关节角、时间戳、参考坐标在日志精度下的差均为 0；周期编号、阶段和路径点 ID 必须完全相同。另将每个时间戳与理想的 16 ms 时间网格比较，允许绝对误差 `1e-6 s`，以覆盖 `f32` 读回精度。

## 版本与运行条件

- remu：`master` 分支，`HEAD` 为 `c59efb4ba0bde2dc5669f0877ede7c342ebae58b`，不是需求基线 `9a03ffd74a0487143d0e797ec0629ae12fae85a6`。运行依赖本次尚未提交的回放、路径输入、MJCF 关节索引生成和 Host HAL 无窗口初始化改动。开始前工作区已有 R1 证据目录。
- 后端：原生 Host Rust 应用 + MuJoCo 3.14.0，未使用 RISC-V 模拟器或 RTL，不涉及客户机 ISA。回放复用 Host HAL 的 `ArmCore`、扫描器和原控制器，不启动监视窗口或轮询 UI 命令。
- Menagerie：由 `nix/mujoco.nix` 固定为 `62ab00f2bc44f6f20c1c9b7a13f3fb1dd41a4e35`。实测场景为 `/nix/store/zv4mjmjnwg5xyclafmibclh56xmsaqzg-mujoco_menagerie-62ab00f/franka_emika_panda/scene.xml`，使用原有场景包装模板。
- 物理步长 `0.002 s`，每次 `commit()` 推进 8 步，即每周期 `0.016 s`。路径速度参数 `0.12 m/s`，保留原有的 `0.008 m` 到点阈值、扫描避障、位置执行器和 IK 热启动，每周期最多 16 次 IK 迭代。
- 不添加交互障碍物。夹爪仍由原来的 `gripper(t)` 驱动，回放时 `t = tick × 0.016 s`，包含稳定阶段，不使用主机墙钟。

## 路径来源与运动过程

本次没有历史鼠标轨迹。录制时通过临时脚本依次调用现有演示窗口的 `ArmUi::add_waypoint`，由 `MotionHost` 发布，Host 应用通过 `read_motion()` 导出最后一组命令（`seq=4`）。录制的是路径点，不是逐周期关节指令。录制时的自动添加和退出逻辑已撤掉；录制日志中的关闭提示来自该自动退出条件，并非手动关闭。两次验收回放使用导出的同一份 CSV，不依赖录制脚本。

输入文件 SHA-256：`8700fc3613a716268ccdcfa27f0c8ca0588e023f7e2061a8dbd8fbccfe5b912b`。坐标系为 MuJoCo 世界坐标系，单位为米。周期编号从 0 开始；表中到达指参考目标首次等于该路径点，不代表机械臂已跟上。

| 路径点 ID | X (m) | Y (m) | Z (m) | 参考目标首次到达的周期 |
|---:|---:|---:|---:|---:|
| 1 | 0.50 | -0.12 | 0.55 | 200 |
| 2 | 0.43 | 0.04 | 0.67 | 308 |
| 3 | 0.52 | 0.14 | 0.57 | 393 |
| 4 | 0.55 | 0.00 | 0.62 | 469 |

## 初始状态与时间窗口

模型生成器从场景中提取旋转关节链并导出 `qpos` 索引。回放核对了模型路径、关节名和索引：`joint1` 至 `joint7` 对应 `qpos[0]` 至 `qpos[6]`，不读取两个手指滑动关节 `finger_joint1`、`finger_joint2`。下表关节角均由 `read_qpos()` 读取，未将 IK 的 `HOME` 当作仿真初值。

| 采样点 | 已提交周期 | 仿真时间 (s) | 七关节角（rad，按 joint1 至 joint7 排列） |
|---|---:|---:|---|
| 首次提交前 | 0 | 0 | `[0, 0, 0, 0, 0, 0, 0]` |
| 稳定阶段结束、运动开始前 | 125 | 2 | `[3.1164894e-11, 0.0065817167, -1.7786809e-6, -1.5771029, -0.00033448456, 1.569649, -0.7853]` |

- **稳定阶段**：周期 0–124，仿真时间 `[0, 2.0) s`，路径点 ID 为 0，保持 `HOME` 对应的末端参考点。这里使用固定等待时间，不以求解器收敛作为切换条件。
- **运动阶段**：周期 125–474，仿真时间 `[2.0, 7.6) s`，共 350 个周期。最后 5 个周期保持末点。两次均按预定周期数退出，与 IK 成功与否无关。

## 更换路径

默认交互命令仍为 `just run-app robot_arm --platform host`。若要自行录制，在 Nix 开发环境中运行第一条命令，在窗口中添加或调整路径点后关闭窗口，再执行第二条命令。导出只保存最后一组路径点，不覆盖同名文件。自定义路径同样受 350 个运动周期的限制，未走完将返回失败。

```sh
just run-app robot_arm app-args=record:target/my-path.csv --platform host
just run-app robot_arm app-args=replay:target/my-path.csv --platform host
```

**范围限制：** 本次只证明该输入在指定 Host 环境下能重复回放，未测量逐周期实际末端位置、跟踪误差或控制指令延迟，也不代表 RTL 的执行时序。
