# 真实机械臂负载：数据、控制器与实测（2026-11-25）

导师要求"调研一个真实的机械臂程序，加载进来，证明负载实时性"。这份文档记录取哪份数据、
它的处理流程是什么、我们实现了什么、以及实测结果。

## 一、结论先行

1. 参考轨迹取自一个真实 Franka 的公开录制数据集，列语义已用数据本身验证。
2. 该项目的宿主侧处理只有关节增量；真正的位姿跟踪由机器人控制箱的
   1 kHz 笛卡尔阻抗控制完成。我们把后者实现出来并测了它。
3. 阻抗控制器在 core 上一次控制周期要 **843,425 拍**。1 kHz 在 50 MHz 下的预算是
   50,000 拍，差 **16.9 倍**；等效需要约 **843 MHz** 的时钟。
4. 开销分布：零空间投影 38%、RNEA 32%、FK 20%、雅可比 1.4%、三角函数约 5%。
   加速的第一目标是线性代数，不是 sin/cos。

## 二、数据来源

| 项 | 值 |
|---|---|
| 数据集 | `lerobot/nyu_franka_play_dataset` |
| 许可 | MIT |
| 项目 | *From Play to Policy: Conditional Behavior Generation from Uncurated Robot Data*（ICLR 2023），arXiv 2210.10047 |
| 规模 | 456 集，44,875 帧，5 fps，state 13 维，action 15 维 |
| 本负载 | episode 141：277 个采样，55.2 s |
| 机器人 | Franka Emika Panda |
| 代码 | `github.com/jeffacce/play-to-policy`（`master`） |

数据文件：`data/chunk-000/file-000.parquet`（6.2 MB）。经 `hf-mirror.com` 下载。

### 列语义（用数据本身验证，非文档）

| 列 | 含义 | 验证 |
|---|---|---|
| `state[0..7]` | 7 个关节角（rad） | 用本仓库 Panda 链做 FK，得到的位置与之误差为 0 |
| `state[7..10]` | 抓取点位置（m） | 等于链的 `tip_pos`，误差 0 |
| `state[10..12]` | 法兰盘 roll / pitch / yaw | `R = Rz(yaw)·Ry(pitch)·Rx(roll)`；相对旋转误差 0 |
| `action[0..12]` | `state[t+1] − state[t]` | 逐元素误差 0 |
| `action[13..14]` | 夹爪 | 取值 {-1,1} × {0,1} |

注意：绝对姿态与链的 `tip_ori` 差一个常量旋转，正好是模型里手爪的 45° 工具旋转
（`TIP_QUAT`）。即数据记录的是**法兰盘**姿态，位置记录的是**抓取点**。

导出格式：`f32` 小端，每个采样 13 个值，落在
`remu_app/bins/robot_ik/src/traj.bin`（14,404 字节）。

## 三、原项目的处理流程

| 文件 | 处理 |
|---|---|
| `envs/franka_play_kitchen/preproc/robot.py` | 观测 = 关节角；动作 = `θ[t+1] − θ[t]`（前向差分，末帧补 0） |
| `envs/franka_play_kitchen/preproc/gripper.py` | 夹爪单独一路，约 10 Hz，只用开/合二值 |
| `envs/franka_play_kitchen/preproc/sync.py` | 各流按固定 fps 重采样对齐 |
| `envs/franka_play_kitchen/control/teleop.py` | 宿主只发 `update_desired_ee_pose(cmd_pos, cmd_quat)`；距离远时用 `0.99·cmd + 0.01·user` 缓动 |
| `envs/franka_play_kitchen/control/robot.py` | 关节空间移动用 Bezier 速度曲线，60 fps |
| 机器人控制箱 | libfranka / polymetis 的笛卡尔阻抗，**1 kHz**（不在仓库里） |

关键：宿主侧不做 IK，也不做动力学。位姿跟踪全部在机器人控制箱内完成。

## 四、我们实现了什么

两个负载变体，都在 `remu_app/bins/robot_ik/`。

### A. 位姿跟踪 IK（对照）

用数据里的 EE 位置 + RPY 作为任务，每 16 ms 解一次阻尼最小二乘：

- 位置 + 姿态（6 维任务、7 自由度）；
- 复用仓库已有的 `kinematics` 求解器。

这是我们自己的控制器，**不等价**于原项目，只作对照。

### B. 笛卡尔阻抗控制（等价实现）

按 `franka_ros` 的 Cartesian impedance 示例实现，与原项目机器人上跑的同类：

```
e_pos = p − p_d
e_ori = −R · vec(q_cur⁻¹ · q_des)
wrench = −K·e − D·(J·q̇)
τ_task = Jᵀ·wrench
τ_null = (I − Jᵀ(JJᵀ + λ²I)⁻¹J)·(K_n·(q₀ − q) − 2√K_n·q̇)
τ = τ_task + τ_null + RNEA(q, q̇, q̈ = 0)
```

- 1 kHz 控制周期；
- 状态取自录制数据（`q` 线性插值，`q̇` 由 5 fps 差分），不做对象仿真；
- 动力学参数由 `mjcf` 从 Menagerie Panda 的 MJCF 抽取（质量、质心、`fullinertia`）。

代码：

| 文件 | 行数 | 内容 |
|---|---|---|
| `src/dynamics.rs` | 375 | FK、雅可比、RNEA、阻抗律、零空间投影 |
| `src/main.rs` | 175 | 1 kHz 循环、插值、计时、阶段微基准 |
| `src/traj.rs` | 23 | 数据解码 |
| `src/kin.rs` | 10 | 编译期生成的模型 |

`mjcf` 侧新增：`<inertial>` 解析与 `MASS` / `COM` / `INERTIA` / `TIP_MASS` / `TIP_COM` /
`TIP_INERTIA` 生成（`extract.rs`、`emit.rs`）。

## 五、结果

对象：core，ISA rv32im，50 MHz，理想存储。原始计数在
`stat-impedance.json`、`stat-ik.json`（remu `stat json` 格式）。

### B. 阻抗控制器（1 kHz，999 个周期）

| | 拍数 | 50 MHz 下折算 |
|---|---|---|
| mean | 843,425 | 16.87 ms |
| min | 838,669 | 16.77 ms |
| max | 847,138 | 16.94 ms |

- 1 kHz 预算 50,000 拍 → 差 **16.9 倍**。
- 单周期 16.87 ms，等价于只能跑 **59.3 Hz**。
- 满足 1 kHz 需要 **843 MHz** 等效时钟。
- 分布几乎不抖（< 1%），因为工作量与数据无关。
- 三次运行 `sum` 完全相同（842,581,741）。

### A. 位姿跟踪 IK（16 ms，255 个步）

| | 拍数 | 50 MHz 下 |
|---|---|---|
| mean | 931,156 | 18.62 ms → 53.7 Hz |
| min | 810,837 | 16.22 ms |
| max | 1,102,310 | 22.05 ms → 45.4 Hz |

- 60 Hz 预算 833,333 拍：mean 超 11.7%，max 超 32.3%。
- 位置残差 max 0.199 mm，mean 0.107 mm；姿态残差低于打印分辨率（0.0000 rad）。
- 关节与录制值最大偏差 0.336 rad（7 自由度对 6 维任务仍有 1 维冗余）。

## 六、阶段拆解（阻抗控制器）

启动期用平台计时器逐段测量，64 次迭代取平均，两次运行完全一致。这一组需要把
`main.rs` 的 `PHASES` 改成 `true`：微基准自己也占用计时器聚合量，所以开了这个开关的
运行不能用于每周期数字。

| 阶段 | 拍数 | 占比 |
|---|---|---|
| 零空间投影（6×6 Cholesky + 7 次回代 + 7×7 投影） | 320,299 | 38.0% |
| RNEA（重力 + 科氏，8 个连杆） | 273,051 | 32.4% |
| FK（四元数累加 + 矩阵转换） | 169,377 | 20.1% |
| 阻抗律 + 拼接 | 29,719 | 3.5% |
| 雅可比 | 12,185 | 1.4% |
| 循环开销（插值、校验和、计时） | 38,794 | 4.6% |
| **合计** | **843,425** | 100% |

单次 `sinf + cosf + sqrtf`（一次 `from_axis_angle`）实测 **6,126 拍**；FK 里 7 次共约
42,900 拍，即整周期的 **5.1%**。

之前"三角函数是主导项"的判断不成立。真正的开销是线性代数和 RNEA 的 3×3 矩阵运算。

## 七、校验

1. 起点处任务误差为零、零空间项为零，输出应只剩重力：
   `tau = [-0.00, 19.14, -25.83, 1.10, 1.66, 0.37, 0.03] Nm`。
   基座关节为 0（竖直轴不产生重力矩），肩/肘 19 / 26 Nm 与连杆质量、力臂相符。
2. 同一 ELF 重复运行，`stat_bench_timer_sum` 逐位相同。
3. 用本仓库模型对学生录制的关节角做 FK，位置与数据集误差 0，相对姿态误差 0。

## 八、口径与限制

- 不做对象仿真：`q` 与 `q̇` 来自录制轨迹，测的是控制器每次计算的拍数。
- `q̇` 由 5 fps 差分得到，比真实 1 kHz 速度粗糙。
- 增益取 `franka_ros` 示例值（150 / 10 / 10），非 libfranka 默认值；对拍数影响很小。
- 零空间用阻尼伪逆（λ² = 1e-4）代替 SVD 伪逆。
- 手指（30 g）未建模。
- 阻抗版本只跑了 1 s（1000 个周期，覆盖 5 个录制采样）。
- 数据导出工具（parquet → f32）目前在仓库外，尚未补齐；数据来源与列定义见第二节。

## 九、复现

在 remu 的 dev shell 里：

```sh
just build-app robot_ik riscv32im
target/release/remu_cli \
  --elf target/app/riscv32im-unknown-none-elf/release/remu_app_robot_ik \
  --isa riscv32im --platform nzea --sim-opt target=core watchdog=10 \
  --batch --startup '{' continue '}' and stat json stat.json
```

默认配置（`PHASES = false`）下聚合计数只含 1 kHz 控制循环。把 `PHASES` 改成 `true`
会在循环前打印 `phase: ...` 一行给出阶段拆解，但那次运行的聚合量混入了微基准，不能当
每周期结果用。

## 十、给导师的三句话

1. 负载是真的：真实 Franka 的录制轨迹，列语义已用模型和数据互证。
2. 原项目的宿主侧只下发关节增量；真正吃算力的是机器人侧的 1 kHz 阻抗控制，我们在核上实现了它。
3. 结果：每毫秒 843k 拍，50 MHz 下差 17 倍；开销集中在零空间投影和 RNEA，不在三角函数。
