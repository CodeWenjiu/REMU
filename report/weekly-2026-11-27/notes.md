# 2026-11-27 · 讨论纪要

日期：2026-11-20 讨论，为下一版周报准备的素材。
素材来源：`report/weekly-2026-11-20/guidance.md`（导师要求）+ 当天的技术讨论。
文中除预算算术外，都还是待验证的结论。

## 一、导师要求（摘要）

- 已有：电机、三维力传感、双目摄像头（空间感知）。
- 现状：6 个电机控制端 + 1 个主控（SoC / FPGA，跑大模型）。
- 目标：TI 芯片换成我们的设计，做电机控制端，实现对应的加速。
- 要求：证明负载实时性；负载要属实、适配场景；调研一个真实机械臂程序并加载进来。
- 传感：力传感接大核；部分数据预处理后送大核，做无损压缩。
- 时间：下周之前调研真实程序。

## 二、由此改变的三个定义

| | 之前 | 之后 |
|---|---|---|
| 被测对象 | core / tile / Ibex | 电机控制端（FOC 控制器） |
| 负载 | `robot_arm`（自造，MuJoCo 闭环） | 真实机械臂程序 |
| 判据 | 每步均值 | 实时性：max 与超限步数 |

测量装置、边界契约、记分卡、工具链可以复用；缺的是真实负载、电机端外设、时限判据。

## 三、要跟导师确认的

1. 替的是电机端还是主控——导师原话两处指向不同（"做电机控制端" vs "主控搭载大模型"）。
2. 一颗核控几路电机。
3. 控制频率（默认假设：20 kHz 电流环）。
4. 主频（50 MHz 下六路几乎不可能，100–200 MHz 更接近 C2000）。
5. 对标型号。
6. "无损压缩"的对象：什么数据、什么带宽、允许多长延迟。

## 四、预算算术

- 20 kHz → 50 µs；50 MHz 下 2500 拍，100 MHz 下 5000 拍。
- 六路平摊：50 MHz 每路 416 拍，100 MHz 每路 833 拍。
- 这个数决定一颗核够不够，也决定加速器有没有必要。一次 FOC 迭代的拍数是待测的第一个数。

## 五、电机对象怎么仿真

测的是控制器拍数，不是控制质量，所以对象模型只需"合理、确定、便宜"。

1. **固定输入的 FOC 内核**（本周可行）：给定三相电流、电角度、目标 d/q，跑一次 FOC + SVPWM，量拍数。不需要对象模型。
2. **事件驱动 plant**（后续）：写 PWM → 主机侧 PMSM 模型推进 → 读 ADC / 编码器。复用 remu 里 arm / scan 的"MMIO 窗口 + 主机模型"模式。
   - 按周期数推进，不用墙钟（CLINT 那次的教训）；
   - 1 µs 步长，一个 50 µs 周期 50 步，六路 300 步，开销可忽略。
3. **六路交错闭环**：相位错开的 PWM 载波，量一个载波周期里的总工作量。

## 六、核的中断：现状与方案

现状（查代码得到，不是推测）：

- `CoreIO` 只有 `clock` / `resetN` / `ibus` / `dbus` / `commit_msg`，没有中断输入；
- `CsrFile` 有 `mstatus` / `mtvec` / `mepc` / `mcause` / `mscratch`，没有 `mie` / `mip`，也没有 trap 入口；
- `Clint` 已经算出 timer interrupt，但 verilator 流里被 `if flow.bridges then false.B` 关掉。

方案：

- 在退休点（`Wbu`）注入，复用现有的 `FlushBus`（mispredict 用的那条）；
- 条件：本轮有指令退休，且 `irq & mie.MTIE & mstatus.MIE`；
- `mepc ← wb.next_pc`；`mcause ← 0x8000_0007`；`mstatus.MPIE ← MIE, MIE ← 0`；`next_pc ← mtvec`；
- `mret`：`PC ← mepc`，`MIE ← MPIE`；
- 代价：流水线排空 + 2 拍。换来的是精确中断，不需要回滚。

Clint 侧把仿真流的 `timer_interrupt` 打开并接到核。

两个坑：电平式中断，ISR 必须改写 `mtimecmp` 才退得出；`mtimecmp` 是 64 位分两次写，写低立即生效。

注意：CLINT 的定时中断不是电机环要的中断源（10 MHz 时基、和 PWM 相位不锁）。它只作为第一个中断源，用来验证通路、量入口延迟。

## 七、difftest 怎么切

| 负载 | 有中断 | 验证方式 |
|---|---|---|
| FOC 内核 | 无 | difftest 照旧 |
| 完整固件 | 有 | 不 difftest；定向测试 + 自检程序 + bench |

带中断的 difftest 要先解决三件事：参考模型的时间基准、参考模型自身的中断、trap 在 commit trace 里的表示（7 参数已冻结）。暂不做。

## 八、加速的三档

1. **CPU 跑环 + 数学加速器**（CORDIC、Clarke/Park/SVPWM 单元）——TI 的做法（TMU + CLA），保留"加载真实程序"；
2. 电流环做成专用序列器，CPU 配参数；
3. 全硬件 FOC——"加载真实程序"这条要求不再成立。

建议先做第 1 档：预算大概率够，加速贡献可测（同段 C 带/不带加速器两组数字），且不赌方向。

## 九、下周计划

1. 一页"落点与场景"确认稿（含第三节的六个问题）。
2. FOC 负载跑起来，出一次迭代的拍数；bench 加 `deadline_cycles` 与超限步数。
3. 中断与 PWM/ADC 触发的 RTL 需求文档。

## 十、待办

- [ ] 确认落点与主频（问导师）
- [x] FOC 负载：ODrive 的电流环已跑起来（12,561 拍/次，见第十二节）
- [ ] FOC：定点 Q15 / FPU 版复测，和 12,561 拍对比
- [ ] 和导师确认：6 路形态（6 颗芯片 / 1 颗 6 核）、加速对象、主频
- [ ] bench：deadline 判据（max + 超限步数）
- [ ] bench：直方图分辨率（或先置空分位数字段）
- [ ] bench：负载与时间解耦（`gripper(t)`）
- [x] RTL：`mie`/`mip` + 退休点 trap + `mret`（2026-11-23 完成，见第十一节）
- [ ] RTL：PWM 中点触发 ADC 的链路

## 十一、中断 RTL 已落地（2026-11-23）

参考的实现：Ibex 的 `ibex_controller` / `ibex_cs_registers`（在指令边界取中断，`mstatus.MIE & mie` 门控，`mepc`/`mcause`/`mstatus` 写序），spike 的 `take_trap`（cause 编码、`MPIE ← MIE`、vectored `mtvec`），remu 的 `remu_state/src/irq.rs`（门控与优先级）。`legacy-baseline` 里没有中断，只有 CSR 寄存器。

实现：

- `CoreIO.irq` 是 32 位设备位图（目前只接 MTIP），经 `Middle` 到 `CsrFile`。
- `CsrFile` 增加 `mie`/`mip`（0x304 / 0x344）：`mip` 读设备线、写丢弃；`irq_take = mstatus.MIE & mie[7] & irq[7]`；`trap_target` 支持 direct / vectored；trap 写 `mepc`/`mcause`/`mstatus`，优先级在退休指令自己的 CSR 写之后；`mret` 做 `MIE ← MPIE`、`MPIE ← 1`、`MPP ← 3`（与 remu 一致）。
- `Wbu`：`takeIrq = retire & irq_take & !is_mret`；trap 与 `mret` 复用 mispredict 的 `FlushBus`，`flush.next_pc` 和 commit trace 的 `next_pc` 一起改成跳转目标；`mepc = wb.next_pc`（下一条本来要执行、实际没执行的指令）。
- `mret`：新增 `SysuOp.MRET` 和解码行（0x30200073）；`PathResult`/`RetireEvent` 加一位 `is_mret`，由 `IntPath` 从 SYSU 的输出带上退休路径。
- `Clint`：`timer_interrupt` 不再在 bridge 流里钉成 0；`mtimecmp` 复位成全 1、去掉零判断（与 remu 对齐）。`NzeaCore`（bridge 流用内部 CLINT）和 `NzeaTile`（设备引脚）都把 timer 线接到 `core.io.irq`；`NzeaCore` 的非 bridge 流新增 `irq` 输入端口。
- difftest 侧带：`nzea_sideband.TrapReport` 从 `CsrFile` 经 `Rf`/`Middle` 到 `Core`，`Debugger` 在 bridge 流里发两个 DPI：`irq_lines(bits)`（电平变化时）和 `trap_state(mepc, mcause, mstatus, is_mret)`（与 trap/mret 的提交同拍）。commit trace 没有改。`trap_state` 报的是事件之后的值：trap 时 `mepc` 是下一条本应执行的地址，`mstatus` 是 `MPIE ← MIE`、`MIE ← 0`、`MPP ← 3` 之后的值；mret 时是恢复之后的值。

验证（都是实际跑出来的）：

- `just dump --target core --isa riscv32i --flow yosys`：通过，解码表 68 行。
- `just dump --target core --isa riscv32im`（verilator 流）：`irq = {24'h0, clint_timer_interrupt, 7'h0}`。
- `just dump --target tile --isa riscv32im`：CLINT 的 `boundary_timer_interrupt` 接进 `Core.irq`。
- remu + nzea，自写 RV32I 程序（3 次定时器中断）：`s0=3`、`s2=0x80000007`、`s3` 落在主循环、`s4=0x1880`（MPIE=1、MIE=0、MPP=M）；`mret` 后继续进中断。
- `remu_app_timer`（未改动的 remu 程序，用 `riscv_rt` 的 trap handler）：`timer: PASS (3 ticks)`。
- `remu_app_timer --difftest remu`（侧带之前）：在第一个 trap 分叉，`ref pc=0x800003cc`（主循环）、`dut pc=0x800000f8`（`_start_trap`），即 DUT 进了中断、ref 没进。
- `remu_app_timer --difftest remu`（侧带之后）：`timer: PASS (3 ticks)`，无失配。
- tile 目标，自写 RV32I 程序：`s0=3`、`mcause=0x80000007`，CLINT → 核的接线在 tile 里成立。tile 目标加 `--difftest remu`：退出码 0、无失配。
- `remu_app_timer` / `hello_world` 在 tile 上没有 UART 输出：RTL UART 按线速发送，程序写完字符就写 finisher 退出，帧没排空；与中断无关。
- `remu_app_hello_world --difftest remu`：无失配。

还没做：

- tile 上的 remu app UART 输出：RTL UART 的排空/退出时序；中断本身已用寄存器检查和 difftest 验证。
- `mip` 的软件读、vectored `mtvec` 的单独定向用例；实现已就位，但这轮只覆盖了 direct `mtvec`。
- 电机环要的中断源：CLINT 的 10 MHz 时基只用来验证通路，PWM 中点触发的 ADC 中断还没接。

## 十二、真实 FOC 案例与关节层落点（2026-11-23）

跑起来了：ODrive 的 FOC 电流环（`Firmware/MotorControl/foc.cpp` / `utils.cpp`，commit `3a2e4dd1`）移植成 RV32IM 裸机程序，在 core 目标上实测：

```
foc: iterations=2000 steps=1 cycles=25122090 cycles_per_iter=12561 checksum=2890785
```

- 50 MHz 下 12,561 拍/次 = 251 µs，单电机约 **3.98 kHz**。
- 20 kHz 的预算是 2,500 拍/次，单路差 **5 倍**。
- 一颗核控 6 路（顺序）：约 **663 Hz**；六颗核各控一路：每颗都差 5 倍。
- 口径：软浮点 + 软件 sqrt + 查表 sin/cos，不是 ODrive 在 Cortex-M4F 上的原样性能；定点 Q15 / FPU 版本会低不少，还没量。

细节、构建命令和 caveat 在 `report/foc/2026-11-23/README.md`。

由这组数得到的判断：

- 关节层不是没有计算，而是并行维度窄（3 相、2 个 dq、6 轴）、电流环是固定的串行链、实时判据是单路延迟。宽并行（GPU/大 SIMD）帮不上；跨轴并行只提高吞吐，不缩短单路 251 µs 的延迟。
- 有效的加速形态是低延迟固定功能（CORDIC、定点 MAC、硬件 Clarke/Park/SVPWM），TI 的 C2000 + CLA/TMU 已经做到位。通用核加宽并行加速器在这层没有优势。
- 还成立的“6 这层”故事只有一个：6 合 1 集成 SoC（共享 PWM/ADC、跨轴同步、确定性），价值在系统集成，不在 FOC 加速。
- 真正吃宽并行算力的是上层（IK、动力学、规划、学习、LLM、视觉），那是另一个加速器方向。

要和导师确认：6 个控制端是 6 颗芯片还是 1 颗 6 核；“加速”加的是 FOC、传感器预处理还是上层；目标主频和对标型号。

## 十三、真实机械臂负载：从公开数据到阻抗控制器（2026-11-25）

导师要“调研一个真实的机械臂程序，加载进来”。本轮把它做实了，细节与原始计数在
`report/robot_ik/2026-11-25/`。

### 13.1 数据

- `lerobot/nyu_franka_play_dataset`，MIT，arXiv 2210.10047（From Play to Policy，ICLR 2023）。
- 真实 Franka，456 集，44,875 帧，5 fps。本负载取 episode 141：277 个采样，55.2 s。
- 列语义用数据本身验证，不靠文档：`state[0..7]` 是关节角（与我们的 FK 位置误差 0）；
  `state[7..10]` 是抓取点；`state[10..12]` 是法兰盘 RPY（`Rz·Ry·Rx`）；
  `action[0..12]` 恰好是 `state` 的前向差分；`action[13..14]` 是夹爪。
- 数据里的姿态是法兰盘，位置是抓取点，两者差一个 45° 工具旋转。

### 13.2 原项目的处理

- 宿主侧：观测是关节角，动作是关节增量；真机只发 `update_desired_ee_pose`。
- 机器人侧：libfranka / polymetis 的笛卡尔阻抗，1 kHz，**不在仓库里**。
- 所以“参考同一个项目的处理过程”落到可执行层面，就是实现那个 1 kHz 阻抗控制器。

### 13.3 两个负载变体（core, rv32im, 50 MHz）

| 变体 | 周期 | 控制器 | mean 拍数 | 50 MHz 下 |
|---|---|---|---|---|
| 位姿跟踪 IK | 16 ms | 仓库 `kinematics`（自己的，仅作对照） | 931,156 | 18.62 ms → 53.7 Hz |
| 笛卡尔阻抗 | 1 ms | 自己实现，等价于 franka_ros 示例 | 843,425 | 16.87 ms → **差 16.9 倍** |

- 阻抗版本满足 1 kHz 需要约 **843 MHz** 等效时钟。
- 同一 ELF 重复运行 `stat_bench_timer_sum` 逐位相同。

### 13.4 开销分布（阻抗，843,425 拍）

| 阶段 | 占比 |
|---|---|
| 零空间投影 | 38.0% |
| RNEA（重力 + 科氏） | 32.4% |
| FK | 20.1% |
| 阻抗律 + 拼接 | 3.5% |
| 雅可比 | 1.4% |
| 循环开销 | 4.6% |

单次 `sinf + cosf + sqrtf` 6,126 拍，FK 里 7 次共约 43k，占整周期 5.1%。
**加速目标是线性代数，不是三角函数。** 之前“三角函数主导”的判断不成立。

### 13.5 校验

- 起点（任务误差 0、零空间项 0）输出只剩重力：
  `[-0.00, 19.14, -25.83, 1.10, 1.66, 0.37, 0.03] Nm`，基座关节为 0，肩/肘量级正确。
- 用我们的 Panda 模型对学生录制的关节角做 FK，位置与数据集误差 0，相对姿态误差 0。

### 13.6 仍缺

- 数据导出工具（parquet → f32）还没入库，目前只有数据集与列定义可查。
- 阻抗版本只跑了 1 s（1000 个周期）；可以扩到整段或多集。
- 未做被控对象仿真，`q̇` 来自 5 fps 差分；增益取 franka_ros 示例值。
- 手指（30 g）未建模，零空间用阻尼伪逆代替 SVD 伪逆。

### 13.7 待办更新

- [x] 真实机械臂负载：公开数据 + 与项目等价的阻抗控制器（`report/robot_ik/2026-11-25/`）
- [ ] 数据导出脚本入库（parquet → `traj.bin`）
- [ ] 阻抗控制器的整段/多集测量
- [ ] 把 843 MHz 这个结论换算成“需要多少并行/定点”的具体方案
