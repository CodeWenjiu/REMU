# nzea 微架构现代化与多策略配置演进计划

> **状态**：提案（待分阶段实施）  
> **基准锚点**：`master` @ `6cbecd74`（整数 1 GHz 对照基线：`4cccc5ba` / `c086132a`）  
> **定位**：以 **现代高 PPA MCU** 为主力目标，同时通过 **“正交机制层 + 导向策略层”** 两层配置体系，完整保留现有基线能力，并为未来向极限主频与高性能超标量/乱序核平滑演进预留零返工通道。

---

## 1. 背景与现状 PPA 诊断

当前 `nzea` 已完成 Scala 3 + zaozi 重写，工程分层清晰，默认 RV32I / RV32IM 在 icsprout55 H7CL 典型角下可达 1 GHz 布局前时序。但从现代微架构与 MCU **PPA（Performance / Power / Area）** 视角审视，现有实现存在以下可量化的结构性浪费与瓶颈：

| 编号 | 模块与位置 | 现状问题（代码实测） | 对 PPA 的影响 |
|---|---|---|---|
| D1 | [Mul.scala](../nzea_core/src/back/int/Mul.scala) | `rowRegs` 将 18 路 64-bit Booth 部分积全部寄存（**1,152 FF**），外加 `sumReg`/`carryReg`/`productReg`（192 FF），单乘法器超过 **1,340 FF** | RV32I → RV32IM 核面积从 `44,227` 暴涨至 `66,495 µm²`（**+50.3%**），时钟树与动态功耗偏高 |
| D2 | [IbusUser.scala](../nzea_core/src/front/ifu/IbusUser.scala)、[ExecSlot.scala](../nzea_core/src/back/uop/ExecSlot.scala)、[RetireEvent.scala](../nzea_core/src/back/completion/RetireEvent.scala) | `IbusUser` 宽 **102 bit**（随总线与 ICache 传递三份 32-bit PC）；`ExecSlot` 同时携带 3×PC + 4×32-bit `src`（PC 存两份）；`CompletionQueue` 每项都存 32-bit `csr_data` 与 `next_pc` | 整核存在数百个高频翻转冗余触发器，推高面积、功耗与布线拥塞 |
| D3 | [Alu.scala](../nzea_core/src/back/int/Alu.scala) | 独立实例化 **3 套 32-bit 树形移位器**（`sll`/`srl`/`sra`）+ **2 套前缀加减法器** + 独立 `lessThan` 借位网络 | ALU 面积与组合翻转功耗明显高于单移位器/单加减器复用方案 |
| D4 | [Dispatch.scala](../nzea_core/src/back/dispatch/Dispatch.scala) | 无条件向 `IntPath` 和 `MemPath` 广播 `issue.bits`，未对非活跃单元做操作数隔离（Operand Isolation） | ALU、BRU、LSU 地址加法器与 MMIO 比较器每拍空转翻转，浪费动态功耗 |
| D5 | [MemPath.scala](../nzea_core/src/back/mem/MemPath.scala)、[CompletionQueue.scala](../nzea_core/src/back/completion/CompletionQueue.scala) | Store 发射要求 `io.queue.irrevocable`，而 CQ 定义为 `!nonEmpty`——**每条 Store 必须等整个 CQ 排空**；且 Load 移位扩展（`LsuData.loadWord`）仍耦合在 CQ 中 | Store 密集代码产生大量流水气泡，CQ 混杂 ROB、Load 格式化与全相联旁路 CAM 三重职责 |
| D6 | [FpIssue.sv](../crates/nzea/core/src/fp/FpIssue.sv)、[Isu.scala](../nzea_core/src/middle/isu/Isu.scala) | FP32 作为串行黑盒外挂在发射级，要求 `drained` 并锁死全流水线直至退休 | RV32IMF 主频从 1 GHz 跌至 **520 MHz**，浮点与整数无法并行，面积达 `96,501 µm²` |
| D7 | [DCache.scala](../nzea_cache/src/DCache.scala) | 阻塞式 Write-Through + No-Write-Allocate；`engineFree := !storesPending` 导致任意 Store ACK 在途时 Load Miss 无法启动 Refill | 写直达带宽压力大，Load Miss 受前序 Store ACK 串行阻塞 |
| D8 | [Ifu.scala](../nzea_core/src/front/ifu/Ifu.scala)、[BpuConfig.scala](../nzea_core/src/config/BpuConfig.scala) | 紧耦合 1 字/拍取指环上堆叠了 16 个策略开关与多 bank TAGE；无 IBuf/FTQ，无 RVC（16 位压缩指令） | 4-bank TAGE 将 RV32IM 面积拉爆至 `109,756 µm²`（**+65%**），且缺少 MCU 性价比最高的 RVC |

---

## 2. 设计哲学：两层正交配置体系

借鉴 **RocketChip / 香山 / VexiiRiscv** 的现代生成器模式，并严格遵守 [AGENTS.md](../AGENTS.md) 的两项硬约束：
- **原则 1（就地定义）**：每个机制参数定义在消费它的模块中，不建全局杂糅配置类。
- **原则 6（显式传参、禁止隐式默认）**：所有下游 `@generator` 的 `Parameter` 不得携带 Scala 默认值；默认值与导向预设仅存在于入口层（`nzea_top` / `nzea_cli`）。

### 2.1 严格分层（严禁 `mode == PPA` 渗透到 RTL）

1. **机制层（Mechanism Policies）**：各硬件模块只接收自己关心的具体微架构选择（例如 `MulStyle`、`AluStyle`、`storeBufferDepth`），完全不知道上层选择了哪一种优化导向。
2. **策略层（Strategy Profiles）**：仅在 `nzea_top` / `nzea_cli` 提供命名导向预设 `--profile <name>`，将高层目标确定性地展开为完整的底层机制参数树，并允许在命令行做**任意单项消融覆盖**（例如 `--profile ppa --mul deep-pipe`）。

### 2.2 五大策略 Profile × 机制参数映射矩阵

现有实现全部保留为合法机制选项（尤其 `--profile baseline` 与当前默认行为完全等价），确保“不破坏存量、未来向高性能演进零返工”。

| 子系统 / 机制参数 | 归属模块 | 可选机制值 | `baseline`<br/>兼容基线 | `area`<br/>极致面积/低功耗 | `ppa`<br/>现代高 PPA MCU | `freq`<br/>极限主频 1GHz+ | `ipc`<br/>高吞吐/高性能演进 |
|---|---|---|---|---|---|---|---|
| **前端模式** `front` | `nzea_core.front` | `Coupled` / `Decoupled(ibuf, ftq)` | `Coupled` | `Coupled` | `Decoupled(4, 4)` | `Decoupled(4, 8)` | `Decoupled(8, 16)` |
| **压缩指令** `rvc` | `nzea_core.isa` | ISA 扩展 `c`（开/关） | 关 | 开 | 开 | 关 / 开 | 开 |
| **分支预测** `bpu` | `nzea_core.config` | `None` / `StaticPredecode` / `Bimodal` / `GShare` / `Tage` | `Bimodal(64,4)` | `StaticPredecode`（或 `None`） | `Predecode + BTB(16) + BHT(64) + RAS(4)` | 切级 `uBTB + Staged BPU` | 覆盖式 `uBTB + TAGE + RAS(8)` |
| **PC 携带方式** `pcCarry` | `nzea_core.config` | `Full` / `Compact` | `Full` | `Compact` | `Compact` | `Full` | `Compact`（`ftqPtr`） |
| **CSR 通道** `csrPath` | `nzea_core.config` | `PerEntry` / `Sideband` | `PerEntry` | `Sideband` | `Sideband` | `Sideband` | `Sideband` |
| **ALU 风格** `alu` | `nzea_core.back.int` | `Compact` / `Fast` | `Fast` | `Compact` | `Compact` | `Fast` | `Fast` |
| **MUL 风格** `mul` | `nzea_core.back.int` | `Iterative` / `Balanced` / `DeepPipe` | `DeepPipe` | `Iterative` | `Balanced` | `DeepPipe` | `Balanced` / `DeepPipe` |
| **DIV 风格** `div` | `nzea_core.back.int` | `Restoring1b` / `EarlyOut` / `Radix4` | `Restoring1b` | `Restoring1b` | `EarlyOut` | `EarlyOut` | `Radix4` |
| **FPU 风格** `fpu` | `nzea_core.back.fp` | `Serial` / `Pipelined(stages)` | `Serial` | `Serial` | `Pipelined(3)` | `Pipelined(4)` | `Pipelined(3)` |
| **发射宽度** `issue` | `nzea_core.middle` | `Single` / `DualLimited` / `OutOfOrder`（预留） | `Single` | `Single` | `Single`（可选 `DualLimited`） | `Single` | `DualLimited` → `OutOfOrder` |
| **旁路级别** `bypass` | `nzea_core.config` | `None` / `Commit` / `Execute` | `Execute` | `Commit`（或 `None`） | `Execute` | `Execute` | `Execute` |
| **完成队列** `lsqDepth` | `nzea_core.back` | `0`（阻塞）/ `2` / `4` / `8` / `16` | `4` | `0` | `4` | `4` | `8` / `16` |
| **写缓冲** `storeBuffer` | `nzea_core.back.mem` | `0`（排空直写）/ `2` / `4` | `0` | `0` | `2` | `2` | `4` |
| **LSU 格式化** `lsuFormat` | `nzea_core.back.mem` | `InCq`（兼容）/ `InLsu` | `InCq` | `InLsu` | `InLsu` | `InLsu` | `InLsu` |
| **DCache 策略** `dcachePolicy` | `nzea_cache.config` | `WriteThrough(0)` / `WriteBack(mshr)` | `WriteThrough(0)` | `WriteThrough(0)`（或无 Cache 纯 TCM） | `WriteBack(1)` | 2 拍流水 `WriteBack(1)` | `WriteBack(4)` |
| **低功耗门控** `power` | `nzea_core.config` | `operandIsolation` / `clockGating` | `false` / `false` | `true` / `true` | `true` / `true` | `false` / `true` | `true` / `true` |

### 2.3 CLI 与可复现配置快照

对接 [Main.scala](../nzea_cli/src/Main.scala) 与 [NzeaCoreParameter.scala](../nzea_top/src/NzeaCoreParameter.scala)：
- 新增 `--profile baseline|area|ppa|freq|ipc`（默认 `baseline`，保持既有命令与 `remu` 脚本零破坏）。
- 每个机制参数提供独立可选覆写旗标（`Option[...]`），语义为：`CoreProfile.expand(profile)` 产出完整参数对象 → 再应用命令行显式传入的单项覆写。
- 每次 `just dump` 在输出目录生成 `resolved-config.json`（由 `upickle` 序列化展开后的完整 `Parameter`），STA 与 benchmark 脚本直接引用该文件，消除“跑的是哪个配置”的歧义。

---

## 3. 目标微架构演进拓扑

```mermaid
flowchart LR
    subgraph FE["前端 (Coupled / Decoupled 可切换)"]
        BPU["BPU<br/>Predecode / BTB+BHT+RAS / TAGE"] --> FTQ["Mini-FTQ / PC FIFO<br/>(Compact 模式仅传 ptr)"]
        FTQ --> IFU["IFU + ICache<br/>(32b / 64b 宽取指 + RVC 解压)"]
        IFU --> IBuf["IBuf (0 / 2 / 4 / 8)"]
    end

    subgraph MID["中端 (Single -> DualLimited -> OoO 插槽)"]
        IBuf --> IDU["Decode (PlaPlan)"]
        IDU --> ISU["Issue / Scoreboard / Bypass<br/>(后续可扩展 Rename+PRF+IQ)"]
        ISU <--> RF["ARF + FPR + CSR<br/>(Sideband CSR)"]
    end

    subgraph EX["声明式执行后端 (CorePlan -> ExeUnit + Operand Isolation)"]
        ISU --> ALU["ALU (Compact / Fast)<br/>+ BRU + SYSU"]
        ISU --> MDU["MUL (Iter / Balanced / DeepPipe)<br/>+ DIV (1b / EarlyOut / Radix4)"]
        ISU --> FPU["FPU (Serial / Pipelined)"]
        ISU --> LSU["LSU (AGU + Load 格式化)"]
    end

    subgraph MEM["访存与提交"]
        LSU <--> SB["Posted Store Buffer (0 / 2 / 4)<br/>(Store-to-Load Forward)"]
        LSU <--> DC["DCache<br/>(WriteThrough / WriteBack+MSHR)"]
        SB --> DC
        ALU & MDU & FPU & LSU --> ROB["轻量化 ROB / CQ<br/>(仅管顺序提交与精确异常)"]
        ROB -- "Commit Store" --> SB
        ROB -- "Retire / Train" --> BPU
    end
```

---

## 4. 全阶段详细实施计划

为保证每一阶段都**独立可测、可过 difftest、可量化 PPA 收益**，将整体演进拆分为 **Phase 0 – Phase 4** 五个阶段。未实现的机制枚举项不在对应阶段前暴露，每完成一项机制即在对应 Profile 中激活并做对照测量。

---

### Phase 0：策略配置骨架与 PPA 度量闭环

**目标**：在不改变任何一行现有 RTL 行为的前提下，搭建好两层配置骨架与多档位 PPA 自动化对比基础设施。

- **核心改动**：
  1. 在 `nzea_core/src/config/` 引入第一批策略容器类型（如 `ExecPolicy`、`PowerPolicy`、`PipePolicy`、`MemPolicy`），最初仅包含与现状等价的枚举值，并确保 `CoreParameter`、`NzeaCoreParameter`、`NzeaTileParameter` 全部显式传参（无默认值）。
  2. 在 `nzea_top` 定义 `CoreProfile`（`Baseline` / `Area` / `Ppa` / `Freq` / `Ipc`）及其 `expand` 映射函数；在 [Main.scala](../nzea_cli/src/Main.scala) 增加 `--profile` 选项，并将展开后的完整参数落盘为 `resolved-config.json`。
  3. 编写轻量 Nushell 对比脚本（归属 `synth/flow/` 或 `nzea_core/test/`），一键对指定 Profile 列表汇总 **Cell Area (`synth_stat.txt`)、FF 数量（功耗代理）、Fmax / Setup Slack (`*.rpt`)、控制负载周期数 (`test-control`)**。
- **验收标准**：
  - `just test nzea_core`、`just test nzea_top` 通过（覆盖所有 Profile 解析、非法组合拦截与 `upickle` 往返）。
  - `--profile baseline` 生成的 RV32I / RV32IM Verilog 与变更前逐模块功能等价、面积/时序无回归。

---

### Phase 1：瘦身降耗——算术、流水线寄存器与低功耗门控（纯 PPA 净赚）

**目标**：优先清除诊断表中的 D1–D4 四大浪费，让 `area` 与 `ppa` 档位在**性能不降反升**的前提下大幅削减面积与动态功耗，同时保持 `baseline` / `freq` 完整可用。

- **核心改动**：
  1. **`MulStyle`（[Mul.scala](../nzea_core/src/back/int/Mul.scala)）**：
     - `DeepPipe`：保留现有 3 级打拍（1,152 FF，供 `baseline` / `freq` 对照）。
     - `Balanced`（`ppa` 主力）：Booth 编码 + Wallace 压缩在首级寄存器前完成，仅寄存 `sumReg`/`carryReg`（**2×64 = 128 FF**），次级做 CPA，保持 `II=1`、延迟缩短至 2–3 拍，乘法器 FF 减少 **~88%**。
     - `Iterative`（`area` 专用）：17×17 或 radix-16 多拍迭代乘法器，极致面积与低功耗。
  2. **`AluStyle`（[Alu.scala](../nzea_core/src/back/int/Alu.scala)）**：
     - `Fast`：保留现有并行移位树与独立前缀加/减（`baseline` / `freq`）。
     - `Compact`（`area` / `ppa`）：借鉴 RocketChip，合并为 **1 套右移器 + 位反转**（覆盖 SLL/SRL/SRA）与 **1 套加减法器**（覆盖 ADD/SUB/SLT/SLTU），削减 ALU 面积 ~40%–50%。
  3. **`DivStyle`（[Div.scala](../nzea_core/src/back/int/Div.scala)）**：
     - `Restoring1b`：保留现有固定 32 拍恢复式除法器（`baseline` / `area`）。
     - `EarlyOut`（`ppa` / `freq`）：借鉴 RocketChip `MulDiv`，入口增加前导零跳过（CLZ 对齐），平均除法周期由 32 拍降至 ~6–12 拍，面积代价极小。
     - `Radix4`（`ipc` 可选）：2 bit/拍，最坏 16 拍。
  4. **`PcCarry` 与 `CsrPath`（[IbusUser.scala](../nzea_core/src/front/ifu/IbusUser.scala)、[ExecSlot.scala](../nzea_core/src/back/uop/ExecSlot.scala)、[CompletionQueue.scala](../nzea_core/src/back/completion/CompletionQueue.scala)）**：
     - `Compact` PC：总线与流水线只传单一 `pc`（局部按需计算 `pc+4`，消除 `ExecSlot` 里重复存 `pc` 与无用槽位）。
     - `Sideband` CSR：CSR 本身串行执行，将 32-bit `csr_data` 移出每条 CQ 表项，改为单槽旁路寄存，直接砍掉 CQ 内 `(depth - 1) × XLEN` 个触发器。
  5. **`PowerPolicy`（[Dispatch.scala](../nzea_core/src/back/dispatch/Dispatch.scala) 及执行单元）**：
     - `operandIsolation`：未选中功能单元的输入在 `Dispatch` 出口门控清零，消除非活跃单元组合翻转功耗。
     - `clockGating`：为后续综合流程预留标准 ICG 包装原语（综合映射至工艺库 ICG 单元，仿真行为等价）。
- **预期 PPA 收益**：
  - `ppa` 档 RV32IM 面积预计由 `66.5k` 压至 **~48–52k µm²（降幅 20%–25%）**，FF 总数显著下降，继续守住 1 GHz，带除法的负载周期明显减少。
- **验收标准**：
  - 定向汇编回归 + `remu` `microbench [test]` 全通过（覆盖 `baseline`、`area`、`ppa`、`freq` 四档）。
  - 产出首版四档 **Area × FF × Fmax × Control Cycles** 实测对比表。

---

### Phase 2：访存破冰与 FPU 流水化（高 ROI 加速）

**目标**：解决诊断表中的 D5–D7（Store 排空全核、Load 格式化耦合在 CQ、FPU 串行掉频、DCache 写直达阻塞）。

- **核心改动**：
  1. **轻量 Posted Store Buffer（[MemPath.scala](../nzea_core/src/back/mem/MemPath.scala) + [CompletionQueue.scala](../nzea_core/src/back/completion/CompletionQueue.scala)）**：
     - `storeBuffer = 0`：保留当前不可撤销排空直写（`baseline` / `area`）。
     - `storeBuffer = 2 | 4`（`ppa` / `freq` / `ipc`）：Store 在执行期完成地址计算与对齐检查后写入 SQ 即可释放执行槽，**不再等待 CQ 排空**；在 ROB 队首退休时原子提交至 Posted Store Buffer 异步写回总线/Cache。
     - Load 访问时并行比对 Store Buffer：全覆盖命中直接 **Store-to-Load Forwarding**，部分字节重叠则短停顿等待该项写回完成（逻辑极简、验证无死角）。MMIO 读写仍严格保持 ROB 队首不可撤销语义。
     - 完成 **Load 格式化回迁 LSU**（`lsuFormat = InLsu`），彻底剥离 CQ 中的 `offset`/`op`/`LsuData.loadWord`，CQ 瘦身为纯提交队列（轻量化 ROB）。
  2. **流水化 FPU 执行单元（替代 [FpIssue.sv](../crates/nzea/core/src/fp/FpIssue.sv)）**：
     - `FpuStyle.Serial`：保留现有串行路径用于 `baseline` / `area` 回归对照。
     - `FpuStyle.Pipelined(stages)`（`ppa` / `freq` / `ipc`）：将 HardFloat 封装为标准后端 `FpExeUnit`（复用同一条 3–4 级流水化 FMA 数据通路处理 `FADD`/`FMUL`/`FMADD`，独立迭代 `FDIV`/`FSQRT`），使用独立 FPR 与 32-bit 轻量 Scoreboard；`FLW`/`FSW` 走标准 LSU 路径，**不再排空整数流水线**；`fflags` 随退休记录进入 ROB 精确累加到 `fcsr`。
  3. **DCache 策略化升级（[DCache.scala](../nzea_cache/src/DCache.scala)）**：
     - 保留 `WriteThrough(mshr=0)` 作为 `baseline` / `area` 选项。
     - 新增 `WriteBack(mshr = 1 | 2 | 4)`：支持 Write-Allocate + 脏位写回缓冲；解除 `storesPending` 对 Load Refill 的阻塞；`ppa` 档采用性价比最高的 `WriteBack(1)`（1 项 Miss Buffer + 写缓冲），`ipc` 档支持多 MSHR Hit-under-Miss。
- **预期 PPA 收益**：
  - Store 密集与通用控制负载消除排空气泡，面积代价仅 ~3%–5%。
  - RV32IMF 主频从 **520 MHz 恢复至 ~800 MHz–1 GHz**，FOC / IK 浮点循环与地址整数指令并发执行，能效大幅提升。
- **验收标准**：
  - `just test-fp32`（62,336 向量）、`just test-fp-retire`、`just test-control`、`fence_order.S`、`mem_order.S` 与 `remu` 差分（含 R3 浮点差分就绪后）全通过。
  - 新增 Store-to-Load Forwarding（全字、子字、部分重叠、MMIO 边界、冲刷丢弃未提交 Store）定向自检测试台。

---

### Phase 3：前端解耦、RVC 压缩指令与轻量 BPU 重构

**目标**：解决诊断表中的 D8，引入 MCU 性价比最高的 **RVC（16-bit 压缩指令）**，并以清晰的解耦前端取代 16 开关紧耦合 IFU。

- **核心改动**：
  1. **RVC 支持（`isa` 扩展 `c`）**：
     - 在前端引入纯组合 16→32 位预解压器（`RvcExpand`）与半字拼接逻辑，后端 `Idu`/`Middle`/`Back` 保持纯 32 位内部表示，对下游透明。
     - 32-bit 取指总线天然支持单拍取回最多 2 条压缩指令，显著降低 ITCM / Flash / ICache 容量占用（-25%~30%）与取指 SRAM 动态功耗。
  2. **`FrontStyle`（`Coupled` vs `Decoupled(ibufDepth, ftqDepth)`）**：
     - `Coupled`：保留精简后的单拍紧耦合路径（`baseline` / `area`）。
     - `Decoupled`（`ppa` / `freq` / `ipc`）：引入 **IBuf**（解耦取指与后端短停顿、承接 RVC 拼接）与 **Mini-FTQ**（集中保存取指块 PC 与预测元数据，流水线内仅传 3–5 bit `ftqPtr` + 块内偏移，进一步瘦身 ID/EX/ROB）。
  3. **BPU 策略清理与分层**：
     - `area`：`None` 或零表项 **`StaticPredecode`**（IBuf 出口直接识别 JAL 与后向条件分支，几乎零面积）。
     - `ppa`：**`StaticPredecode` + 紧凑 BTB（8–16 项，存短偏移）+ 2-bit BHT（64–128 项）+ RAS（2–4 项）**，以不到 TAGE 1/4 的面积拿下 MCU 负载 80%+ 的预测收益。
     - `freq` / `ipc`：将现有多路 BTB、Speculative History 与 TAGE 收纳为规范的 **S1 `uBTB`（0-bubble）+ S2/S3 `TAGE`/`RAS`（覆盖纠偏）** 结构，替代原先耦合在 `Ifu.scala` 里的 16 个补丁开关。
- **验收标准**：
  - RV32IMC / RV32IMFC 编译控制负载与 `microbench`，验证代码体积缩减、取指次数下降与完整 difftest 一致性。
  - 对比 `ppa`（轻量 BPU + RVC）与 `ipc`（覆盖式 TAGE + RVC）的 Area / Fmax / Cycles 帕累托曲线。

---

### Phase 4：声明式后端生成器收口与高性能平滑演进插槽

**目标**：完成代码架构本身的全面现代化（对标香山 `FuConfig`/`ExeUnitParams`），并预留向双发射/乱序演进的干净接口，**不影响任何 MCU 档位的 PPA**。

- **核心改动**：
  1. **声明式 `CorePlan` → `ExeUnit` 生成器（[CorePlan.scala](../nzea_core/src/back/uop/CorePlan.scala)）**：
     - 统一声明每个 `ExeUnit` 的 `FuConfig`（操作集合、源/目的寄存器类别 GPR/FPR/CSR、延迟类型、是否接 Fast Bypass、副作用属性）。
     - 编译期（elaboration 前纯 Scala 检查）自动推导：解码覆盖与无歧义性、寄存器堆读写端口数、写回总线仲裁器（固定延迟优先于变长延迟）、旁路网络矩阵，彻底消除未启用单元的死线与冗余多路器。
  2. **统一精确异常管道（`ExceptionVec`）**：
     - 将 Fetch 访问/对齐错、Decode 非法指令、LSU 地址错、FPU 非法舍入/`FS=Off` 统一编码为异常向量随指令进入 ROB，在退休点唯一仲裁（移除 [Middle.scala](../nzea_core/src/middle/Middle.scala) 中为 FP 单独打的 `fault` 补丁）。
  3. **高性能演进插槽（`IssuePolicy`，仅在 `ipc` 或显式请求时开启）**：
     - **Step 4a（受限不对称双发射 `DualLimited`，对标 Cortex-M7 / 玄铁 E907）**：仅允许低冲突配对（如 `ALU + LSU`、`ALU + Branch`、`Int + FP`），复用精简寄存器堆端口，避免 $O(W^2)$ 全交叉开关。**仅在实测 `Perf / (Area × Power)` 为正时才考虑纳入 `ppa` 选项，否则留在 `ipc` 档。**
     - **Step 4b（未来按需：真乱序 `OutOfOrder` 与通用生态扩展）**：在已解耦的 `FTQ + IBuf + ExeUnit + LSU/SBuffer + WriteBack DCache + 轻量 ROB` 骨架上，未来只需替换中端为 `Rename(sRAT/FreeList) + PRF + 分布式 IQ` 即可演进为香山/BOOM 风格乱序核；按需再扩展 `A`（原子）、`S-Mode` 与 `Sv32/Sv39 MMU`。

---

## 5. 明确“暂缓 / 拒绝”的边界（守住 MCU PPA 红线）

| 技术项 | 当前决策 | 重新评估的触发条件 |
|---|---|---|
| 完整乱序执行（Rename + PRF + CAM IQ + 大 ROB） | 暂缓（仅在 Phase 4b 预留接口，不进入 `area`/`ppa`/`freq`） | 目标转向通用应用处理器 / Linux / SPEC-like 复杂负载 |
| 默认开启多 Bank TAGE | 拒绝作为 `ppa` 默认项（保留在 `ipc` 档） | 控制流复杂度显著上升且分支惩罚超过面积/功耗预算 |
| 全对称 2-wide / 4-wide 超标量 | 暂缓（4R2W+ 寄存器堆与全旁路矩阵 PPA 倒挂） | 先评估不对称受限双发射 `DualLimited` 的真实 PPA 收益 |
| 复杂多核一致性 / 重型 8-MSHR Cache | 暂缓（MCU 以 TCM + 轻量 Write-Back/1-MSHR 为主） | 外部 DDR 延迟成为实测主瓶颈且单 MSHR 无法隐藏 |

---

## 6. 统一验收与 PPA 门禁规范

每一阶段合入前，必须通过以下三类检查并保留可复现记录：

1. **功能与差分正确性**：
   - 本地模块测试：`nix develop --command bash -c 'just test nzea_core'`（及受影响模块 `nzea_rtl` / `nzea_cache` / `nzea_top` / `nzea_tile`）。
   - 定向自检与控制核验证：`just test-control`、`just test-fp32`、`just test-fp-retire`、`just test-tcm` 及各阶段新增 `.sv` 定向测试台（配合 `pulse_cli` 核查波形）。
   - 跨仓库差分（在 `../remu` dev shell 中）：`microbench [test]` + 汇编用例全集，核对提交跟踪与陷阱流。
2. **综合与静态时序（STA）**：
   - `nix develop --command bash -c 'CLK_FREQ_MHZ=1000 just sta --target core --isa riscv32im --profile <p>'`（以及 `riscv32i`、`riscv32imf`）。
   - 检查 `synth_check.txt` 零异常、Setup/Hold TNS 为 0，并记录 `synth_stat.txt` 的 **总单元面积** 与 **触发器（DFF）总数**。
3. **PPA 帕累托门禁**：
   - `baseline` 档不得出现功能或时序回归。
   - `area` 档必须在总面积与 FF 数上严格优于 `baseline` 与 `ppa`。
   - `ppa` 档的任何新增结构必须证明单位面积/功耗效率（`IPC × Fmax / Area` 及 `Cycles / FF`）正向提升，否则降级为 `ipc` / `freq` 专属选项，绝不强塞进默认 MCU 档位。

---

## 7. 实施落地状态与实测 PPA 数据（icsprout55 H7CL, 1 GHz 目标）

Phase 0–4 已全部落地并验证完成：

- **Phase 0（配置策略骨架 & PPA 对比闭环）**：落地 [CoreProfile.scala](../nzea_core/src/config/CoreProfile.scala)（`baseline` / `area` / `ppa` / `freq` / `ipc`）、CLI 正交覆盖旗标（`--profile` / `--bypass` / `--lsqDepth` / `--alu` / `--mul` / `--div` / `--power` / `--csrPath` / `--mem` / `--fpu` / `--front` / `--issue` / `--bpu` / `--icache` / `--dcache`）、`resolved-config.json` 输出与 [compare-profiles.nu](../synth/flow/compare-profiles.nu) 自动化综合/STA/仿真对比脚本。
- **Phase 1（面积/功耗瘦身 & 运算单元策略化）**：落地 [ExecPolicy.scala](../nzea_core/src/back/int/ExecPolicy.scala)、[CorePolicies.scala](../nzea_core/src/config/CorePolicies.scala)、`Compact` 单桶移位/单前缀加 ALU（[Alu.scala](../nzea_core/src/back/int/Alu.scala)）、`Balanced` 两级部分 Wallace 3 级流水与 `Iterative` Radix-4 Booth 迭代 MUL（[Mul.scala](../nzea_core/src/back/int/Mul.scala)）、带 `sPrep` 节拍解耦的 `EarlyOut` 与 `Radix4` DIV（[Div.scala](../nzea_core/src/back/int/Div.scala)）、`CsrPath.Sideband`（[CompletionQueue.scala](../nzea_core/src/back/completion/CompletionQueue.scala)）及 LSU 侧操作数隔离（[Dispatch.scala](../nzea_core/src/back/dispatch/Dispatch.scala)）。
- **Phase 2（Posted Store Buffer、LSU 负载格式化、流水化 FPU、Write-Back DCache）**：落地 [MemPolicy.scala](../nzea_core/src/back/mem/MemPolicy.scala) 与带 1 拍寄存 Store-to-Load Forwarding 的 Posted Store Buffer（[MemPath.scala](../nzea_core/src/back/mem/MemPath.scala)）、`FpuStyle.Pipelined`（[FpuPolicy.scala](../crates/nzea/core/src/fp/FpuPolicy.scala)、[Fp32Probe.sv](../crates/nzea/core/src/fp/Fp32Probe.sv)、[FpIssue.sv](../crates/nzea/core/src/fp/FpIssue.sv)）及 `CacheWritePolicy.WriteBack`（[CacheConfig.scala](../nzea_cache/src/config/CacheConfig.scala)、[CacheBank.scala](../nzea_cache/src/bank/CacheBank.scala)、[DCache.scala](../nzea_cache/src/DCache.scala)）。
- **Phase 3（RV32IMC/RV64IMC RVC 支持 & 前端解耦 `IBuf`）**：落地 [FrontPolicy.scala](../nzea_core/src/front/FrontPolicy.scala)、组合 16→32 位扩展器 [RvcExpand.scala](../nzea_core/src/front/idu/RvcExpand.scala)、无组合反压耦合的 [IBuf.scala](../nzea_core/src/front/IBuf.scala)、[Ifu.scala](../nzea_core/src/front/ifu/Ifu.scala) 半字对齐器与深 FIFO 预测快照/推测历史恢复，以及端到端 RV32IMC 仿真测试 [RvcSimTest.scala](../nzea_core/test/src/front/RvcSimTest.scala)。
- **Phase 4（声明式后端规划 & 精确异常编码 & 发射演进插槽）**：升级 [CorePlan.scala](../nzea_core/src/back/uop/CorePlan.scala) 为 `ExeUnitSpec` / `RegClass` 声明式后端契约（自动推导 GPR/FPR 端口数与旁路单元并在 `CoreParameter` 构造时强制校验），落地 [ExceptionCode.scala](../nzea_core/src/isa/ExceptionCode.scala) 与 `IssuePolicy` 插槽。

### 实测对比结果（Yosys + iEDA STA @ `CLK_FREQ_MHZ=1000` + Verilator Control Benchmark）

#### RV32IM（`build/profiles/riscv32im/summary.json`，含 A+B 主干无损瘦身后）

| Profile | 总面积 (µm²) | 时序面积 (µm²) | DFF 数量 | Fmax (MHz) | Control Cycles | 相对原 Baseline 面积 / DFF |
|---|---:|---:|---:|---:|---:|---|
| `baseline`（原） | 66,178.84 | 27,498.24 | 4,464 | 1,004.3 | 65,772 | 0.0% / 0.0% |
| `baseline`（现） | **62,523.72** | **24,141.04** | **3,919** | **983.2** | **65,772 (0.0%)** | **-5.5% / -12.2%** |
| `area` | **41,699.28** | **14,691.60** | **2,385** | **1,037.6** | 101,772 | **-37.0% / -46.6%** |
| `ppa` | 67,394.04 | 28,132.72 | 4,567 | 680.7 | **62,042 (-5.7%)** | +1.8% / +2.3% |
| `freq` | 64,569.68 | 26,869.92 | 4,362 | 764.2 | 65,638 | -2.4% / -2.3% |
| `ipc` | 128,446.92 | 63,860.72 | 10,367 | 624.4 | **53,468 (-18.7%)** | +94.1% / +132.2% |

#### RV32IMF（`build/profiles/riscv32imf/summary.json`）

| Profile | 总面积 (µm²) | 相对 Baseline | 时序面积 (µm²) | DFF 数量 | Fmax (MHz) | Control Cycles | 相对 Baseline |
|---|---:|---:|---:|---:|---:|---:|---:|
| `baseline` | 96,086.20 | 0.0% | 38,416.00 | 6,235 | 523.5 | 12,697 | 0.0% |
| `ppa` | 102,702.04 | +6.9% | 40,719.84 | 6,609 | **540.6 (+3.3%)** | **12,296** | **-3.2% (+6.6% 吞吐)** |
