# 真实机械臂负载：SERL 轴孔装配、力闭环与实测（2026-11-25）

导师要求"调研一个真实的机械臂程序，加载进来，证明负载实时性"。这份文档记录选了哪个开源
项目、它的哪部分被搬到核上、三维力如何闭环、以及实测结果。

## 一、结论先行

1. 场景取自 Berkeley RAIL 的 **SERL**：真实的 Franka 轴孔装配，任务位姿、控制参数、
   力接口都有公开出处。
2. 控制器是 **`serl_franka_controllers` 的笛卡尔阻抗律**，逐项移植到裸机核上：
   误差钳位、积分项、增益滤波、关节 1 零空间缩放、力矩变化率饱和。
3. 三维力接入它自己的观测通道（`tcp_force`，来自 `K_F_ext_hat_K`）：销孔接触模型产生力，
   经一阶滤波后同时用于**导纳修正**（改变命令位姿）、接触检测和力限，回路是闭合的。
4. 在 core 上一次 1 kHz 控制周期要 **862,258 拍**。1 kHz 在 50 MHz 下的预算是
   50,000 拍，差 **17.2 倍**；等效需要约 **862 MHz** 的时钟。
5. 力闭环部分只增加 **0.38%**（+3,281 拍），开销仍在 FK、RNEA 和零空间投影。

## 二、场景来源

| 项 | 值 |
|---|---|
| 项目 | SERL — Self-Improving Embodied Robot Learning（Berkeley RAIL） |
| 控制器仓库 | `rail-berkeley/serl_franka_controllers`（C++ / ROS） |
| 任务仓库 | `rail-berkeley/serl`，`serl_robot_infra/franka_env/envs/peg_env/` |
| 机器人 | Franka Emika Panda |
| 控制频率 | 1 kHz（Franka FCI 的实时控制回路） |
| 任务 | 把 peg 插入槽中，视觉 + 阻抗柔顺 + 三维力观测 |

任务位姿取自 `peg_env/config.py`：

```python
TARGET_POSE = [0.5906, 0.0777, 0.0938, 3.1099, 0.0147, -0.0079]   # m, [yaw, pitch, roll]
RESET_POSE  = TARGET_POSE + [0, 0, 0.1, 0, 0, 0]                  # 上方 10 cm
```

两套参数：

| | COMPLIANCE（自由运动） | PRECISION（接触后） |
|---|---|---|
| 平移刚度 / 阻尼 | 2000 / 89 | 3000 / 89 |
| 旋转刚度 / 阻尼 | 150 / 7 | 300 / 9 |
| 平移 / 旋转积分增益 | 0 / 0 | 0.1 / 0.1 |
| 平移误差钳位 | 3 mm（x,y）/ 10 mm（z） | 10 mm |
| 旋转误差钳位 | 0.02 rad | 0.05 rad |

控制器默认值取自 `serl_franka_controllers`：`filter_params = 0.005`、`delta_tau_max = 1.0`、
零空间刚度 0.2、关节 1 零空间刚度 100。

## 三、原项目的控制律

`src/cartesian_impedance_controller.cpp` 每 1 ms 执行：

```
e_pos = p − p_d                       # 逐轴钳位
e_ori = −R · vec(q_cur⁻¹ · q_des)     # 最短弧，逐轴钳位
e_i  += e                             # 平移钳到 ±0.1，旋转 ±0.3
τ_task = Jᵀ(−K·e − D·(J·q̇) − Ki·e_i)
qe = q₀ − q,  dqe = q̇                # 关节 1 分别乘 j1 刚度 / 2√j1 刚度
τ_null = (I − Jᵀ·pinv(Jᵀ))·(K_n·qe − 2√K_n·dqe)
τ = τ_task + τ_null + coriolis
τ = τ_prev + clamp(τ − τ_prev, ±1.0 Nm)
```

周期末尾把刚度、阻尼、积分增益、零空间刚度、目标位姿（平移线性、旋转 slerp）按
`filter_params` 向目标值滤波。

## 四、三维力与闭环

### 4.1 接口

SERL 的力来自 Franka 的估计外力：

- `robot_servers/franka_server.py` 读 `K_F_ext_hat_K`，取前 3 项作为 `force`，经 `/getforce` 暴露；
- `franka_env/envs/franka_env.py` 把它放进观测 `state["tcp_force"]`（3 维）。

### 4.2 简单版传感器（`src/force.rs`）

| 项 | 实现 |
|---|---|
| 接触模型 | 销半径 10 mm、孔半径 10.5 mm、倒角 2 mm；孔心相对示教位姿偏 3 mm |
| 侧向力 | 穿透量 × 5000 N/m，方向指向孔心 |
| 轴向力 | 摩擦 0.2 × 侧向力；触底后 20000 N/m × 深度 |
| 传感器 | 一阶低通（α = 0.2） |

### 4.3 闭环怎么合上

```
力 F  ──→ 导纳：Δx = F / 3000 N/m ──→ 命令位姿 x_cmd = x_ref + Δx
                                              │
                                              ▼
                     位置伺服（被控对象）：q ← q + 0.2 · J⁺(x_cmd − x(q))
                                              │
                                              ▼
                                    FK 得到新的 x(q) ──→ 力 F（回到起点）
```

- 接触（>2 N）后从 COMPLIANCE 切到 PRECISION；
- 力超过 20 N 时停止下插（安全限）；
- 实测：约 0.95 s 接触，峰值 **5.95 N**，导纳把命令最多推开 **1.98 mm**。

力矩层的阻抗控制器每周期照常计算，它的输出是本次测量的对象。

## 五、我们实现了什么

`remu_app/bins/robot_ik/`：

| 文件 | 行数 | 内容 |
|---|---|---|
| `src/dynamics.rs` | 613 | FK、雅可比、RNEA、完整阻抗律、零空间投影、位置伺服被控对象 |
| `src/main.rs` | 218 | 1 kHz 循环、任务位姿、启动期 IK、力闭环、计时 |
| `src/force.rs` | 78 | 销孔接触模型、传感器滤波、力范数 |
| `src/kin.rs` | 10 | 编译期生成的模型 |

和原实现的差异（都记在文档里）：

| 项 | SERL | 本实现 |
|---|---|---|
| 零空间伪逆 | 阻尼 SVD（λ=0.2） | 阻尼 Cholesky（λ=0.2） |
| `coriolis` | libfranka 的模型 | 自己的 RNEA（重力 + 科氏） |
| 被控对象 | 真机 | 位置伺服 + 运动学约束（见 4.3） |
| 力传感器 | Franka 估计外力 | 销孔接触模型 |
| 手指 | 含在模型里 | 未建模（30 g） |

## 六、测量设置

- 对象：core，ISA rv32im，50 MHz，理想存储。
- 周期：1 ms，共 1100 个（1 s 下插 + 0.1 s 接触保持）。
- 命令：`RESET_POSE → TARGET_POSE` 线性下插，叠加导纳修正。
- 启动期用仓库的 `kinematics` 求解器对两个位姿做 IK（残差 0.13 mm / 0.11 mm，0.001°）。
- 计时：平台 `BenchTimer` 只包住 `controller.update()`；力模型、导纳、伺服被控对象都在窗口外。

## 七、结果

原始计数：`stat-serl-closed.json`（remu `stat json` 格式）。

| | 拍数 | 50 MHz 下折算 |
|---|---|---|
| mean | 862,258 | 17.25 ms |
| min | 832,508 | 16.65 ms |
| max | 868,529 | 17.37 ms |

- 1 kHz 预算 50,000 拍 → 差 **17.2 倍**。
- 等价需要 **862 MHz**，或者说这个控制器在 50 MHz 上只能跑 58 Hz。
- 分布几乎不抖（< 4.4%），工作量与数据无关。
- 两次运行 `sum` 完全相同（947,621,315）。
- 力矩：最大 84.5 Nm，均值 67.0 Nm。

### 各版本对照

| 版本 | 周期 | mean 拍数 | 说明 |
|---|---|---|---|
| 位姿跟踪 IK | 16 ms | 931,156 | 仓库 `kinematics`，仅作对照（`stat-ik.json`） |
| 简化阻抗（franka_ros 示例） | 1 ms | 843,425 | 无钳位/积分/滤波（`stat-impedance.json`） |
| SERL 完整阻抗 | 1 ms | 858,977 | 无外力（`stat-serl.json`） |
| SERL + 力（未闭环） | 1 ms | 861,194 | 力只做检测（`stat-serl-force.json`） |
| **SERL + 力闭环** | 1 ms | **862,258** | 当前版本（`stat-serl-closed.json`） |

与无外力版本相比，力闭环增加 3,281 拍（0.38%）。

## 八、开销分布

在简化阻抗版上测得（完整律只多钳位/积分/滤波/饱和，力闭环部分约 3k 拍）：

| 阶段 | 拍数 | 占比 |
|---|---|---|
| 零空间投影（6×6 Cholesky + 7 次回代 + 7×7 投影） | 320,299 | 38.0% |
| RNEA（重力 + 科氏，8 个连杆） | 273,051 | 32.4% |
| FK（四元数累加 + 矩阵转换） | 169,377 | 20.1% |
| 阻抗律 + 拼接 | 29,719 | 3.5% |
| 雅可比 | 12,185 | 1.4% |
| 循环开销 | 38,794 | 4.6% |
| **合计** | **843,425** | 100% |

单次 `sinf + cosf + sqrtf`（一次 `from_axis_angle`）实测 6,126 拍；FK 里 7 次约 42,900 拍，
占整周期 5.1%。加速的第一目标是线性代数，不是三角函数。

## 九、校验

1. 启动期 IK 残差：RESET 0.13 mm / 0.001°，TARGET 0.11 mm / 0.001°。
2. 力矩量级：重力项在起点处 `[-0.00, 19.14, -25.83, 1.10, 1.66, 0.37, 0.03] Nm`
   （基座关节为 0，肩/肘与连杆质量、力臂相符）。
3. 力闭环：约 0.95 s 接触，峰值 5.95 N；导纳把命令推开 1.98 mm 后力回落，
   说明回路确实闭合（力变大 → 命令偏移 → 力变小）。
4. 同 ELF 两次运行 `stat_bench_timer_sum` 逐位相同。

## 十、口径与限制

- **被控对象是位置伺服，不是力矩驱动的刚体动力学**：阻抗控制器输出的力矩不参与
  被控对象的状态更新；力闭环走的是"导纳改命令 → 伺服跟命令"这条路径。
  这在位置控制关节的机器人上是常见架构，但没有覆盖"力矩驱动下的力控"。
- `q̇` 由伺服每周期的关节增量除以周期得到。
- 力模型是几何弹簧，不含噪声、零漂、安装偏置。
- 阻尼 Cholesky 代替 SVD 伪逆。SVD 更贵，所以这个数字偏乐观。
- 手指（30 g）未建模；力矩未限幅（原实现由 Franka 的力矩上限兜底）。
- 任务位姿按"法兰 * 工具旋转"解释；SERL 的 `O_T_EE` 与 Franka 的 `F_T_EE` 配置有关，
  这里采用与另一份数据一致的约定。

## 十一、复现

在 remu 的 dev shell 里：

```sh
just build-app robot_ik riscv32im
target/release/remu_cli \
  --elf target/app/riscv32im-unknown-none-elf/release/remu_app_robot_ik \
  --isa riscv32im --platform nzea --sim-opt target=core watchdog=10 \
  --batch --startup '{' continue '}' and stat json stat.json
```

## 十二、给导师的三句话

1. 场景是真的：SERL 的 Franka 轴孔装配，位姿、参数、控制律、力接口都来自公开仓库。
2. 三维力按它的 `tcp_force` 接口接进来并闭环：接触检测、导纳修正、力限都生效，
   实测接触力峰值 5.95 N、命令偏移 1.98 mm。
3. 结果：每毫秒 862k 拍，50 MHz 下差 17 倍；力闭环只占 0.38%，开销集中在零空间和 RNEA。

## 附录：另一份真实轨迹数据（已验证，未作为当前负载）

早期尝试用 `lerobot/nyu_franka_play_dataset`（MIT，arXiv 2210.10047）的 episode 141
作为命令流，并用数据本身验证了它 13 列状态的语义：

- `state[0..7]` 是关节角，与我们的 FK 位置误差 0；
- `state[7..10]` 是抓取点位置；
- `state[10..12]` 是法兰盘 roll/pitch/yaw，`R = Rz·Ry·Rx`，相对旋转误差 0；
- `action[0..12]` 恰好是 `state` 的前向差分。

该数据没有对应的任务和参数，所以最终改用 SERL 的装配场景。列语义的验证结果保留，
可作为"如何确认数据语义"的方法记录。
