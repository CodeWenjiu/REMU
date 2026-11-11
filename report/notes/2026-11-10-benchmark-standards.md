# 机器人 / 具身 benchmark 与延迟、带宽：调研速记

日期：2026-11-10
用途：下一期周报"为什么自建 benchmark"一节的素材
状态：临时记录，未整理成稿；数字与引文均来自下列来源

## 一句话结论

不存在能横向比较"具身闭环"的事实标准。存在的只有三个各自划界的局部标准：

- **RobotPerf**：ROS 2 计算图层的算力评测；
- **MLPerf Automotive**：车载感知推理；
- **MLPerf Tiny / Embench / CoreMark**：芯片级。

闭环控制延迟、内存/总线带宽，都没有标准。

## 最有力的一条论据

RobotPerf 规范原文：

> "There are no globally accepted industry standards for benchmarking robotic systems. The closest
> initiative to a standardization effort in robotics is the European H2020 Project EUROBENCH which
> aimed at creating the first benchmarking framework for robotic systems in Europe focusing on
> bipedal locomotion. The project has been completed in 2022 ... however there're no public plans to
> escalate the project to other types of robots, nor the tools have been used elsewhere."

来源：<https://github.com/robotperf/benchmarks/blob/main/benchmarks/README.md>

即：EUROBENCH（双足运动）2022 年结项后没有推广；RobotPerf 是最接近"事实标准"的东西，但它自己
定位为 ROS 2 上的算力评测套件，不是机器人性能标准。

## 三个局部标准

| 标准 | 对象 | 指标 | 覆盖面 | 与我们的关系 |
|---|---|---|---|---|
| RobotPerf (<https://arxiv.org/abs/2309.09212>) | ROS 2 计算图 | latency、system reaction time、message latency、execution latency、throughput（msg/s、B/s）、power、perf/W、memory | 感知 / 定位 / 控制 / 操作 / 导航；黑盒 + 灰盒 | 层级最接近，但需要 ROS 2 软件栈 |
| MLPerf Automotive (<https://mlcommons.org/benchmarks/mlperf-automotive/>) | 车载推理加速器 | 99.9 分位延迟（原文："The main KPI is latency as automotive is a real-time, and often, functional safe system."） | 仅感知：2D 检测、2D 分割、3D 检测 | 我们要比的是控制，不是感知 |
| MLPerf Tiny / Embench / CoreMark | MCU / 嵌入式核 | 推理延迟与能耗 / cycles per iteration | 芯片级 | 唯一能真正对外横比的一层 |

## RobotPerf 的控制类实测说明了什么

控制类 benchmark 确实存在（`c1`–`c5`：joint trajectory controller、diff drive、forward command
的 position/velocity/acceleration），但实测数据说明它测的是控制节点的计算延迟：

| 硬件 | 指标 | 值 | 备注 |
|---|---|---:|---|
| Intel i7-12700H | latency | 0.55 ms（max；mean 0.08，rms 0.10，min 0.02） | grey-box，update rate **10 Hz**，lost 0.00% |
| NVIDIA AGX Orin | latency | 1.47 ms（max；mean 0.21，rms 0.24，min 0.03） | 同上，lost 0.20% |
| Intel i7-12700H | power | 8.30 W | 与同一组延迟一起报 |
| Intel i5-13600K | throughput | 10 fps | 配置出来的速率 |

10 Hz 的周期是 100 ms，0.08 ms 的控制器计算只占 **0.08%**。这类 benchmark 证明的是"控制节点不是
瓶颈"，**不代表**"传感器 → 执行器"的物理闭环延迟。

RobotPerf 的指标定义值得借用的词：

- **latency**：任务开始到完成的时间；
- **system reaction time**：外部刺激到达 → 系统开始动作；
- **software system reaction time**：刺激到达软件 → 软件执行对应动作（更易测量）；
- **message latency / execution latency**：消息发布 → 回调调用；事件 → 回调调用；
- **bandwidth / throughput**：msg/s 与 bytes/s（**中间件层**，不是内存带宽）；
- **power / performance-per-watt / memory**；
- **real-time / determinism**：按截止时间完成的能力；同一事件导致同一行为、同一顺序。

我们的 `robot_arm` 更接近它定义的 **system reaction time**（含 I2C 传感读取 + 运动指令下发），
而不是 `c1`–`c5` 测的控制器计算延迟。这是我们可以主张的差异点。

## "延迟/控制频率"在论文里的实际口径

从 8 µs 到 150 ms，差四个数量级，因为"端到端"的起止点各不相同：

| 工作 | 报的量 | 数字 |
|---|---|---:|
| 腿足控制（<https://arxiv.org/abs/2101.12255>） | 控制频率、sensorimotor delay | 20 Hz–1 kHz；延迟 35–60 ms |
| 腿足稳定性控制（<https://arxiv.org/abs/2609.17405>） | 控制频率 | 49 Hz |
| 端侧 VLA（<https://arxiv.org/abs/2603.03380>） | 端到端延迟 | 150.5 ms（约 6.6 Hz） |
| 单步扩散策略（<https://arxiv.org/abs/2604.03540>） | 端到端延迟 | 9.5 ms |
| FPGA SNN 控制（<https://arxiv.org/abs/2601.21222>） | 端到端延迟 | 8 µs |
| 超声伺服（<https://arxiv.org/abs/2511.00983>） | 闭环控制频率 | >60 Hz |

具身任务层的 benchmark（Habitat、BEHAVIOR、LIBERO、RoboMimic 等）只报成功率，不报时间。
社会导航领域的综述也明确说没有共识：<https://arxiv.org/abs/2510.22448>
（"the scientific community has not yet achieved an agreement on how Social Robot Navigation should
be benchmarked"）。

## 带宽

- RobotPerf：msg/s、bytes/s，**中间件吞吐**；
- 具身论文：bandwidth 多为通信受限条件（如 AgentComm-Bench 把带宽崩塌当作干扰维度）；
- 内存 / 总线带宽：没有标准；
- 我们能报的：bytes/step、事务/step、平均等待/事务。

## 对周报的落地

报告分三层，每层标明"这一层和谁比"：

| 层 | 我们报什么 | 外部参照 | 可比性 |
|---|---|---|---|
| 芯片 | CoreMark / Embench cycles/iter、面积、Fmax | Ibex / CVA6 / Rocket 公开数 | 真横比 |
| 平台 | 取指/数据等待、bytes/step、延迟分布 | RobotPerf 的指标定义（借口径，非合规） | 有条件 |
| 闭环 | 控制步 cycles、折算控制频率、jitter / p99 | 无 | 只能自比 |

三条待办：

1. **补 jitter 和分位数**：现在只有单步 cycles，把 startup 窗口放长，跑几十步，报
   mean / max / p99，格式对齐 RobotPerf 的 `note` 字段。
2. **CoreMark / Embench cycles/iter 作为唯一对外锚点**，把我们的核放进文献。
3. **不声称与论文横比**：`robot_arm` 的 64 线扫描负载没有第二个人跑，数字只用于内部对象对比。

## 参考链接

- RobotPerf 论文：<https://arxiv.org/abs/2309.09212>
- RobotPerf 规范：<https://github.com/robotperf/benchmarks/blob/main/benchmarks/README.md>
- RobotPerf 控制类 c1：<https://github.com/robotperf/benchmarks/tree/main/benchmarks/control/c1_rrbot_joint_trajectory_controller>
- MLPerf Automotive：<https://mlcommons.org/benchmarks/mlperf-automotive/>
- ros2_tracing（灰盒探针，平均开销 0.0033 ms）：<https://arxiv.org/abs/2201.00393>
- TinyML 基准的早期论述（"lack of a widely accepted benchmark"）：<https://arxiv.org/abs/2003.04821>
- 具身系统层分析（ISPASS 2025）：<https://arxiv.org/abs/2504.18945>
