# 论文与开源 RTL 收集

目的：给 `subjects/`（外部对象）找候选。记录每篇论文声称的延迟改进、开源程度、接入成本。

## 怎么记

每条记录包含：论文（标题/作者/venue/DOI）、主张、RTL（仓库/许可证/语言/总线）、能否套进 `subjects/README.md` 的边界、状态。不确定的字段写「待核实」。

## 基线核（已核实）

| 项目 | 论文 | RTL | 总线 | 许可证 | 接入 |
|---|---|---|---|---|---|
| Ibex | 源自 PULP Zero-riscy，PATMOS 2017，DOI `10.1109/PATMOS.2017.8106976` | `lowRISC/ibex`，SystemVerilog | ibus/dbus valid-ready | Apache-2.0 | 低 |
| SERV | 无正式论文；用户手册 + 演讲 | `olofk/serv`，Verilog | Wishbone 变体（精简） | ISC | 中 |
| CVA6 | Zaruba & Benini，IEEE TVLSI 2019，DOI `10.1109/TVLSI.2019.2926114` | `openhwfoundation/cva6`，SystemVerilog | AXI | Solderpad（GitHub 标 NOASSERTION，版本待核实） | 高 |
| CV32E40P | Gautschi et al.，IEEE TVLSI 2017，DOI `10.1109/TVLSI.2017.2654506`；Schiavone et al.，PATMOS 2017，DOI `10.1109/PATMOS.2017.8106976` | `openhwfoundation/cv32e40p`，SystemVerilog | 自定义 | Solderpad（GitHub 标 NOASSERTION，版本待核实） | 中 |
| X-HEEP | Machetti et al.，ISVLSI 2025，DOI `10.1109/ISVLSI65124.2025.11130281` | `x-heep/x-heep`，SystemVerilog | 系统总线（外设/加速器） | Apache-2.0 with SHL-2.1 | 中 |
| VexRiscv | 无单独正式论文，多篇引用 | `SpinalHDL/VexRiscv`，SpinalHDL 生成 Verilog | AXI/AHB/Wishbone | 待核实 | 中 |

### 说明

- **Ibex**：RV32EC / RV32IMC / RV32IMCB；CoreMark 0.904 / 2.47 / 3.13；面积 16.85–66 kGE（Yosys）。自带 Simple System，可直接跑裸机 ELF。接入成本最低。
- **SERV**：bit-serial，Artix-7 上 125 LUT；Wishbone 变体缺信号，接 LiteBus 需要仔细对齐 `cyc`/`ack`。性能极低，只适合 `null` 微基准。
- **CVA6**：6 级、单发射、RV64 I/M/A/C，AXI。`robot_arm` 是 riscv32i，接 CVA6 需要 64 位构建；规模大，Verilator 编译慢。
- **CV32E40P**：4 级、RV32IM[F|Zfinx]C + PULP 扩展。可以通过 X-HEEP 间接接入，省掉自己写总线 shim。
- **X-HEEP**：可配置 MCU，支持 CV32E20/E40P/E40PX/E40X，Verilator + baremetal/FreeRTOS。不是专门为控制延迟设计，但作为“外部平台”比裸核完整。

## 控制延迟方向（已检索）

### ReconROS / fpgaDDS / AutonomROS

- **Design of Distributed Reconfigurable Robotics Systems with ReconROS**，Lienen & Platzner，arXiv:2107.07208（ACM TRETS）。
- **ReconROS Executor: Event-Driven Programming of FPGA-accelerated ROS 2 Applications**，Lienen & Platzner，arXiv:2201.07454。
- **fpgaDDS: An Intra-FPGA Data Distribution Service for ROS 2 Robotics Applications**，Lienen, Middeke, Platzner，arXiv:2303.00532。声称比软件 ROS2 快 13.34 倍，jitter 降低两个数量级。
- **Mapping and Optimizing Communication in ROS 2-based Applications on Configurable System-on-Chip Platforms**，Lienen, Nowosad, Platzner，arXiv:2306.12761。
- **AutonomROS: A ReconROS-based Autonomous Driving Unit**，Lienen et al.，arXiv:2309.02026。声称降低 turnaround time、提高帧率、降低 CPU 负载。

- RTL/框架：`Lien182/ReconROS`，GPL-2.0，Tcl/C++，FPGA + ROS2 集成。
- 接入：不是裸机 ELF，需要它的 FPGA shell 和 ROS2 运行时，不能直接套进 `subjects/` 边界。适合作为“控制总延迟”的参考对照，而不是第一个接入对象。

### HOMI

- **HOMI: Ultra-Fast EdgeAI platform for Event Cameras**，arXiv:2508.12637（2025）。事件相机 + Zynq UltraScale+ MPSoC，1000 fps 低延迟闭环。
- 开源状态待核实：论文描述的是自研加速器，未给代码链接。
- 接入：输入是事件相机，不是通用核，不适合当前框架。

### 只有分析、没有可接入 RTL 的工作

- **RT-Safe: Benchmarking Agent Safety in Real-Time Embodied Environment**，arXiv:2610.09294。论证决策延迟本身会变成物理风险，可作为“为什么要测延迟”的引用。
- **The Speedup Paradox: Rethinking Inference Speed-Quality Trade-off in Embodied Tasks**，arXiv:2606.28529。分析框架，代码在 `thu-ee-acts-lab`，不是 RTL。
- **SpecVLA: Algorithm-Architecture Co-Design for Efficient VLA Inference**，arXiv:2608.15636。GPU + 机器人专用模块，未开源 RTL。
- **Characterizing VLA Models: Identifying the Action Generation Bottleneck for Edge AI Architectures**，arXiv:2603.02271。边缘硬件分析，不是 RTL。

## 结论

1. **第一个接入对象选 Ibex**：总线最接近 LiteBus，Verilator 流程完整，能跑裸机；它是基线，不是延迟突破。
2. **控制延迟方向最接近的开源工作是 ReconROS/fpgaDDS**，但它是平台级（ROS2 + FPGA shell），和当前 `subjects/` 的“裸机 + LiteBus + BenchTimer”契约不兼容。
3. HOMI 如果确认开源，输入是事件相机，需要另一套边界；暂不纳入。
4. 没有找到“具身智能控制延迟突破 + 开源 + 可直接接入 LiteBus 的单核 RTL”。如果后续发现，按本文件字段补一条。

## 检索记录

- 2026-11-18，arXiv 搜索：
  - `ReconROS` → 5 篇；
  - `control loop latency robot FPGA` → HOMI（1 篇）；
  - `embodied intelligence latency hardware` → 18 篇，多数是 VLA/推理，不是 RTL；
  - `HERO heterogeneous robot SoC` → 无结果（此前记忆中的 HERO 项目未能确认）。
- GitHub API：`Lien182/ReconROS`（GPL-2.0）、`openhwfoundation/{cva6,cv32e40p}`、`x-heep/x-heep`。

## 待办

- [ ] 核实 CVA6 / CV32E40P / VexRiscv 的许可证具体版本；
- [ ] 核实 HOMI 是否开源；
- [ ] 选 Ibex 配置（`small` 或 `maxperf`），写 `subjects/ibex/`；
- [ ] 跑 `null` 微基准，对比 `core` / `tile` 的固定开销。
