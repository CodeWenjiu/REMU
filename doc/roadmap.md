# nzea-RT 面向控制负载的可配置处理器核

**截至 2026 年 12 月 17 日，A0–A7 都有实现或测量结果，仍有设计和验收项未完成。** 原七轴机械臂的通信实验已经暴露出设备通信瓶颈。50 MHz 下，机械臂接收 8 个路点、读取扫描数据并提交目标就用了 813,364 周期，超过 16 ms 预算 13,364 周期，尚未计入逆运动学。另一项独立实验中，RV32IMF 的 FOC 计算段只需 1,631–1,633 周期。两项实验的负载和计时边界不同。

**nzea-RT** 是工作名称，现有模块名保持不变。本文保留原设计目标和验收条件，并在各项旁标明当前状态。A0 对照版本为 `ba5b4b69`。详细配置、命令、ELF 哈希和测量记录见[核心基线](../goal/core-baseline.md)。

**[Ahead BTB reads and compressed targets](../goal/core-baseline.md#ahead-btb-reads-and-compressed-targets)**　Four-bank TAGE with a 32-entry four-way RAM BTB reached 1,003.8 MHz before layout on RV32IM. Compressing targets reduced Core area from 109,756 to 104,708 at 992.8 MHz. Both ran the control workload in 54,866 cycles. The following measurements are historical.

**[Early restart timing](../goal/core-baseline.md#early-restart-timing)**　The 32-entry four-way register BTB with two TAGE banks and early restart reached 1,026.2 MHz on RV32IM before layout. The control run took 55,267 cycles, an estimated 53.86 µs. With 350 ps extra instruction input delay, the estimate fell to 967.6 MHz. Four-bank TAGE peaked at 996.6 MHz in this comparison. The following measurements are historical.

**[Pipelined BTB fills and early restart](../goal/core-baseline.md#pipelined-btb-fills-and-early-restart)**　The 16-entry four-way Bimodal and two-bank TAGE profiles passed pre-layout 1 GHz on RV32I and RV32IM. Bimodal took 58,476 RV32IM cycles, down 11.09% from the default at 17.84% more mapped area. The 32-entry variants and early restart still miss setup. Both options remain opt-in.

**[Staged TAGE lookup](../goal/core-baseline.md#staged-tage-lookup)**　The compact two-bank profile reached 1 GHz before layout with 9 ps setup margin on RV32I and 1 ps on RV32IM. Staging saved 439 RV32IM cycles over inline lookup at 12.85% more mapped area. Four-way TAGE still missed setup by 173 ps. The default remains Bimodal.

**[Direction prediction and BTB allocation](../goal/core-baseline.md#direction-prediction-and-btb-allocation)**　BTB associativity, TAGE training latency and speculative history are configurable. With 32 conditional targets and four ways, Bimodal took 56,059 RV32IM cycles and missed 1 GHz setup by 173 ps. Pipelined TAGE with speculative history took 55,875 cycles, increased mapped Core area by 14.40% over four-way Bimodal and missed setup by 523 ps. The eight-entry conditional Bimodal profile took 62,176 cycles and met 1 GHz on RV32I and RV32IM. The default remains unchanged.

**[Predictor configuration](../goal/core-baseline.md#predictor-configuration-and-jump-predecode)**　Core and Tile can select direction and target storage, BTB protection, return tags and jump predecode independently. With a two-entry stack, register BTB and AUIPC/JALR predecode, RV32IM took 62,308 cycles at 5.25% more mapped area than the default. RV32I and RV32IM passed the 1 GHz pre-layout check. Adding JAL predecode reduced RV32IM to 62,125 cycles and missed RV32I setup by 13 ps.

**[Return prediction and queue occupancy](../goal/core-baseline.md#return-prediction-and-queue-occupancy)**　With independent return tags and a two-entry stack, RV32IM took 63,503 control cycles, down 3.45% from the default at 4.50% more mapped area. The default still omits the stack. After the CSR fix and the queue change, RV32I and RV32IM pass 1 GHz before layout with either predictor. Both RV32I variants miss setup with an additional 350 ps instruction response delay.

**[Front end](../goal/core-baseline.md#small-btb-replacement) and [immediate decode](../goal/core-baseline.md#immediate-decode-timing)**　Shortening fetch and changing the four-entry BTB reduced RV32IM control cycles from 73,484 to 68,104 and then 65,772. Splitting immediate selection by bit range preserved the execution traces. Before the CSR and queue changes, with an assumed 350 ps instruction response delay at 1 GHz before layout, RV32IM setup improved from −8 to +12 ps and RV32I stayed at +32 ps. Both still miss setup at 500 ps.

**Core 提频与发射结果 (`4cccc5ba`)**　默认 RV32I、RV32IM 在 icsprout55 H7CL 典型工艺角下都通过了 1 GHz 综合后静态时序检查，建立时间裕量分别为 26 和 19 ps。与 `b092c157` 相比，`issue_order` 到 MMIO 结束标记退休分别从 52、93 拍降至 49、90 拍，IPC 提高 6.12%、3.33%，单元面积变化为 −1.99%、+0.75%。A0 用时分别为 50、99 拍。RV32IMF 的 520 MHz 和控制负载数据沿用上一轮记录，本轮未复测。见[测量口径与波形对比](../goal/core-baseline.md#gpr-forwarding-and-issue-throughput)。这些结果仅适用于布局布线前的 Core，平台时钟和设备预算保持原值。

## 阶段总览

| 阶段 | 当前状态 | 主要证据与尚未解决的问题 |
| --- | --- | --- |
| [A0 整数基线](#a0) | 基线已建立 | 四种 ISA 均核对过 ELF 和执行结果。62 组矩阵在集成 F 前通过，当前工作树复测了四种 ISA 的 CQ4 配置。 |
| [A1 生成器](#a1) | 部分完成 | 已统一操作编码宽度、队列标签和转发项数。寄存器端口、资源冲突和结果路由尚未全部由计划推导。 |
| [A2 发射、完成与副作用](#a2) | 定向测试通过，职责拆分未完成 | 已验证同一 GPR 多次在途写入、逆序返回、标签回绕、迟到响应、MMIO 和 FENCE。队列模式的加载格式化仍在 CQ 内。 |
| [A3 独立乘除法](#a3) | 定向验收通过 | 乘法可每周期启动一次，已覆盖返回冲突、取消和顺序退休。 |
| [A4 提前恢复与返回地址栈](#a4) | 定向验收通过 | 已测各类分支的恢复损失。返回地址栈可选，默认预测器保持不变。 |
| [A5 单精度浮点](#a5) | 本地功能验收通过，集成 Core 通过 520 MHz | 62,336 个参考向量通过。浮点串行执行，未做外部 F 差分测试。独立单元使用另一套映射，2 ns 下仍有违例。 |
| [A6 片上紧耦合存储器](#a6) | 功能与短程序测量完成，时序未收敛 | 已测冷启动、预热和同一存储体争用。关闭缓存的 Tile 有时序违例，开启缓存的 TCM 配置尚无完整综合报告。 |
| [A7 中断与设备时限](#a7) | 已测量，8 路点通信超期 | 48 次定时中断均返回。8 个路点的单帧通信超期 267.28 µs，完整闭环的最坏执行时间仍未知。 |

## 设计决策

按程序顺序每次发射一条指令，允许独立功能单元（FU）乱序完成。每个结果用标签标识，处理器按程序顺序每次退休一条指令。提供可选的标准 FP32、指令和数据紧耦合存储器（ITCM、DTCM），并为小型系统保留阻塞实现。

优先衡量每个控制步的周期数、步长波动、中断响应、面积和可达频率。有功耗数据后再比较每步能耗。每周期退休指令数（IPC）用于诊断。若更快的核无法改善控制回路，应优先选择能留出截止时间余量的较小实现。

第一阶段不引入寄存器重命名、乱序发射、双发射、RVV、TAGE、自定义 FOC 指令、新总线或通用插件框架。只有测量表明某项技术能消除具体瓶颈时才重新评估。

**现状**　整数乘除法和加载可与独立指令重叠，浮点操作串行执行。阻塞模式和可选 TCM 已保留。已有控制段周期、时序和面积数据，尚无功耗或每步能耗数据。

## 依据与适用范围

[历史磁场定向控制（FOC）实验](../report/2026-12-04/foc-2026-11-23/README.md)使用软件浮点，2,000 次迭代共耗费 25,122,090 周期，平均每次 12,561.045 周期。假设主频为 50 MHz、控制频率为 20 kHz，每个控制步的预算只有 2,500 个时钟周期。即使不预留采样和执行器时间，也需要加速 5.02 倍。若仅靠消除一项开销达标，该项至少要占原用时的 80.1%。[历史内核](../report/2026-12-04/foc-2026-11-23/foc.cpp)使用预先计算的输入并计算校验和，无法据此推断真实闭环的最坏耗时。

[机器人负载计数器](../report/2026-12-04/robot_ik-2026-11-25/)记录了理想内存下 RV32IM Core 的完整运行。下表的 IPC 为退休数除以周期数，误预测率以已解析分支为分母，其余停顿率以周期数为分母。CQ 指完成队列。

| 负载 | IPC | 已解析分支误预测率 | 执行槽忙 | 等待操作数 | CQ 满 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 逆运动学（IK） | 0.485 | 69.83% | 3.83% | 0.53% | 0 |
| 简化阻抗控制 | 0.488 | 71.00% | 4.02% | 0.51% | 0 |
| SERL | 0.483 | 71.40% | 3.86% | 0.56% | 0 |
| 力检测 | 0.483 | 71.15% | 3.83% | 0.51% | 0 |
| 力反馈 | 0.483 | 70.90% | 3.75% | 0.52% | 0 |

IK 共运行 246,172,220 周期，退休 119,281,598 条指令，冲刷流水线 16,540,599 次，平均每千条退休指令冲刷 138.67 次。已解析分支可能来自错误路径，冲刷次数也不等于最终退休的误预测分支数。事件可能重叠，不能把百分比相加或直接换算成加速比。调整预测表之前应先复现基线，按分支类型测量重定向损失。上述数据不足以支持加深 CQ。

**现状**　已用相同输入比较 A0 与当前实现的 FOC 和机器人接触力计算段。每段运行 4 步，去掉首步后只剩 3 个样本。完整 `robot_ik` 计划运行 1,100 步，在第 400 步停止。下面的短程序结果不能替代历史整机数据，也不能给出最坏执行时间（WCET）上界。

## 起点与兼容性

下表左列描述重构前的设计和兼容要求，右列对应[当前实现和测量](../goal/core-baseline.md)。

| 原始设计与要求 | 当前状态 |
| --- | --- |
| [Core](../nzea_core/src/Core.scala) 由 Front、Middle、Back 组成，取指路径只处理定长 32 位指令。保留 `riscv32i`、`riscv32im`、`riscv64i`、`riscv64im` 已实现的[指令行](../nzea_core/src/front/idu/inst/Insts.scala)。[Isa](../nzea_core/src/isa/Isa.scala) 能解析扩展名并不保证硬件实现或通过一致性测试。 | **已保留**。四种整数配置均可生成并执行定向程序，另增 RV32IMF。尚无完整 ISA 一致性结论。 |
| 在替代方案有测量依据前保留[顶层默认值](../nzea_top/src/NzeaCoreParameter.scala)。默认 RV32I、复位 PC `0x80000000`、50 MHz、执行旁路、`Bimodal(64, 4)`、`lsqDepth=4`。保留 `None`、`Commit`、`Execute` 及 I/IM 的 Core 总线、提交与陷阱接口。 | **已保留**。仅 F 配置增加浮点退休接口。裸 Core 的数据总线对每笔写请求也需要返回应答。 |
| [发射级](../nzea_core/src/middle/isu/Isu.scala)顺序读取操作数，[后端](../nzea_core/src/back/Back.scala)只有一个 `isex` 槽。[分派级](../nzea_core/src/back/dispatch/Dispatch.scala)原本可以提前释放访存指令，整数指令通常等待完成。目标是分离请求接收与运算完成。 | **整数路径已实现**。队列模式下，乘除法启动时预留槽位，后续独立指令可继续。浮点路径仍需等旧指令退休。 |
| [完成队列](../nzea_core/src/back/completion/CompletionQueue.scala)为所有指令排序。尽管参数名为 `lsqDepth`，深度 0 表示阻塞，非零深度必须是至少为 2 的二次幂。原队列还负责加载格式化。[转发网络](../nzea_core/src/back/forward/Forward.scala)原先按指令年龄提供数据，加深队列前应测量成本。 | **两种模式均保留**。当前按物理槽位跟踪写入者，已验证深度 0、2、4、8 的相关配置。加载格式化尚未完全移出 CQ，未确定更深队列的成本收益。 |
| 以[写回级](../nzea_core/src/middle/wbu/Wbu.scala)的退休、分支恢复、机器定时器中断、MRET 和提交跟踪为基准。提前恢复分支时仍须保持精确的体系结构状态。 | **定向测试通过**。分支在执行级重定向，较老的退休陷阱、中断和 MRET 优先。 |

## 生成器的描述、解析与硬件生成

`CoreConfig(isa, defaultPc)` 与微架构、平台配置分离。参数随使用它的模块定义，在现有 Top 配置树中组合，跨模块传参必须显式。命名配置只组合兼容的参数，避免把默认值散落在各构造函数中。**现状**　配置分层已保留，下列三个候选组合仍处于实验阶段。

| 步骤与目标 | 当前状态 |
| --- | --- |
| **描述**。扩展 [CoreParams](../nzea_core/src/config/CoreParams.scala) 和 `OpProducer`，分别描述操作语义和具体实现。列明源与目的寄存器类别、立即数、控制字段、副作用、可用单元、延迟、启动间隔、取消方式及资源占用。例如 FLW 使用 LSU 并写 FPR，转换指令可以读 FPR、写 GPR。 | **部分完成**。[CorePlan](../nzea_core/src/back/uop/CorePlan.scala) 已描述整数和访存操作集合及单元时序。寄存器类别、副作用、取消和资源需求仍分散在解码、发射及执行逻辑中。 |
| **解析**。用确定性的纯 Scala 计划在生成前检查解码歧义、操作覆盖、位宽、寄存器端口、资源冲突和完成容量。推导编码、端口、旁路、标签位宽和结果路由，消除 [OpWindow](../nzea_core/src/back/uop/OpWindow.scala) 对 IntOp、MemOp 最大位宽的重复计算。 | **部分完成**。`OpWindow` 已使用计划给出的位宽。解码检查能拒绝重叠和缺少实现的操作。`CompletionPlan` 校验深度并推导标签、槽位及转发项数。端口冲突、结果带宽和路由尚未统一推导和校验。 |
| **生成**。只向各 `@generator` 传递相关的可序列化参数。通过 Scala 选择消除未启用的单元、寄存器文件、端口、多路选择器输入和计数器。避免传递闭包或使用可变的全局 FU 注册表，检查实际生成的硬件。 | **主要结构已核对**。I 配置没有乘除法单元，非 F 配置没有浮点单元和浮点跟踪端口，阻塞模式没有 CQ 和带标签的长延迟结果端口。尚未逐项核对所有选择器输入与计数器。 |

复用 `Srcs`、`FuView`、`OpWindow` 和 [RTL 标准库](../nzea_rtl/src/stdlib/)的编码、`Qmc`、`PlaPlan`、静态向量、算术、多路选择、转发和流水级交接机制。每个边界都应明确选择 `FlushHandover` 策略，核内调度策略留在 Core。**现状**　已沿用现有组件，分支恢复和退休冲刷的作用范围见下文。

| 候选配置 | 目标结构与待测问题 | 当前状态 |
| --- | --- | --- |
| 最小型（Minimal） | 阻塞、无预测器、无 FPU。满足截止时间的最小实现有多大？ | 已测阻塞和顺序取指的功能，尚未找出满足期限的最小配置。 |
| 控制型（Control） | RV32IMF、四项 CQ、双模预测器、返回地址栈（RAS）和 Tile TCM。能留下多少余量，步长有多稳定？ | 各组件已有结果，尚未用这套完整组合测量闭环。 |
| 性能型（Performance） | 分别扩大预测表或加深 CQ。收益能否抵消面积和时序代价？ | 已比较预测器。CQ 深度 2 和 8 有功能记录，缺少单独改变深度的性能、面积与时序对照。 |

## 执行约定

### 发射、依赖与结果

| 设计约定 | 当前状态 |
| --- | --- |
| 仅在 `valid && ready` 时交接请求。队列模式下，接收、预留 CQ 项和登记写入者必须原子完成。单元启动前必须确保有地方接收结果。阻塞模式下由同一指令占用执行槽直至完成。 | **已实现**。乘除法启动时预留物理槽位。满队列允许队首离开与新项分配同时发生。 |
| 发射时读齐操作数，避免读后写（WAR）冲突。写后读（RAW）依赖最新写入者，按旁路策略等待或转发。允许同一 GPR 的多次写入（WAW）同时在途，仍按程序顺序退休。忽略 `x0` 写入，`f0` 可写。 | **定向测试通过**。IS/EX 中的写入者优先，CQ 中每个 GPR 仅最新写入者可转发或阻塞读取。已覆盖连续改写、依赖转发和两次同目的加载逆序返回。CSR 和浮点依赖保留原有串行约束。 |
| 请求随带有效位、标签和操作信息。分别定义延迟和启动间隔。受阻的响应须保持稳定直至接收或取消，已接收的操作不得依赖上游继续占用发射槽。 | **整数长延迟路径已验证**。MUL 随流水线传递元数据，DIV 锁存输入并可保持结果。浮点指令单独保留至写回。 |
| 先采用快速结果通路和共享的长延迟通路。并发返回时通过缓冲、反压或预留带宽容纳不可暂停的流水线。仲裁必须持续推进，落选结果不能丢失或重复完成。 | **冲突用例通过**。MUL 优先，DIV 在获准前保持结果并拒绝新请求。已测同时返回和冲刷，尚无任意流量下的进展证明。 |
| CQ 保存体系结构结果与退休信息，LSU 负责大小、偏移、加载扩展和在途总线事务。仅允许最老且已完成的有效指令退休一次，同步更新寄存器、标志、CSR 和跟踪记录。 | **部分完成**。已按序退休。[MemPath](../nzea_core/src/back/mem/MemPath.scala) 管理在途事务，队列模式的 CQ 仍保存偏移及操作类型，并调用 `LsuData.loadWord` 格式化加载数据。 |
| 分离 CQ 标签和六位总线标签。按实际在途事务管理标签，冲刷后排空或丢弃旧响应。旧响应可能跨多次回绕，不能只靠一位代际标志区分新旧响应。组合测试满队列、同时释放与分配、取消和迟到返回。 | **数据路径定向测试通过**。加载标签 0–31 直到收到真实响应才释放，碰到占用标签就停发。写入使用标签 32，最多允许 32 笔未应答写入。冲刷保留这些占用记录。 |

### 副作用与恢复

| 设计约定 | 当前状态 |
| --- | --- |
| 到达不可撤销点才允许发出存储或有副作用的读。在退休边界串行处理 MMIO、CSR 更改和屏障。接受不可逆请求前确定中断边界，陷阱返回后不得重放。保留旧指令并抑制年轻指令的所有体系结构副作用。 | **定向测试通过**。存储与 MMIO 等待较老 CQ 项离开，待处理的 MRET 阻止新请求。同一 CSR 有在途写入者时后续访问等待，修改在退休时生效。已接受的设备事务会推迟中断，见 [A7](#a7)。 |
| 写请求被接收后可退休，全局可见性仍取决于后续完成。每笔 [LiteBusRW](../nzea_rtl/src/bus/LiteBus.scala) 请求必须有一次回显 `user` 和 `id` 的响应。[直写 DCache](../nzea_cache/src/DCache.scala) 传递真实下游写应答。FENCE 等此前所有数据读写应答到齐才释放执行槽，不等待设备动作结束。 | **已实现并验证**。已测裸总线和插入 DCache 的情况，冲刷不会提前清空写计数。裸 Core 的外部接入方也须满足写应答约定。 |
| 分支单元解析并只重定向一次。按年龄取消年轻指令及取指元数据，保留旧结果。更老的退休陷阱、中断和 MRET 优先。冲刷时恢复预测状态，退休时避免重复跳转。 | **重定向已验证，预测状态恢复有限**。[BRU](../nzea_core/src/back/int/Bru.scala) 在首个执行周期解析，清除取指缓冲 和 ID/IS，保留当前分支及较老 CQ 项。退休重定向还会清除 IS/EX、CQ、长运算和 RAS。双模表在解析后训练，被后续中断取消的训练不会回滚。 |
| 保留顺序取指和双模预测。区分条件分支、JAL、JALR、调用和返回，遵守 `x1`、`x5` 的 RAS 提示。可选栈在解析时更新，退休重定向时清空，取指不做推测性更新。试验 128 项 PHT、16 项 BTB、8 项 RAS 和两项取指队列。 | **已实现并做对照**。[RAS](../nzea_core/src/front/ifu/bp/Ras.scala) 支持协程先弹后压、空栈回退和满栈替换最老项。已比较表容量和 RAS，取指缓冲固定为两项，未单独测其容量收益。 |

### 单精度浮点

| 设计目标 | 当前状态 |
| --- | --- |
| 首先面向 RV32IMF，使用[标准 F 扩展](https://github.com/riscv/riscv-isa-manual/blob/main/src/unpriv/f-st-ext.adoc)，不采用 Zfinx 或自定义算术。提供 32 个 32 位 FPR、三源融合乘加、加载与存储、算术、除法与平方根、转换、比较、搬运、分类和舍入模式。 | **已集成**。增加 26 个解码项。[FpIssue](../crates/nzea/core/src/fp/FpIssue.sv) 等旧指令退休，算术、访存和浮点 CSR 共享一个串行执行位置。目前仅支持 RV32IMF 这一种 F 组合。 |
| 实现 `frm`、`fflags`、`fcsr`、`mstatus.FS`。退休时累积标志，取消的操作不得修改标志或脏状态。舍入模式变更和受影响的操作串行化。 | **定向测试通过**。退休时才写 FPR、FCSR 和 FS 脏状态。FS 禁用或使用保留的舍入模式会触发非法指令异常。 |
| 先独立封装评估 [FPnew](https://github.com/pulp-platform/cvfpu)。仅需 FP32 时，比较 OpenE906 除法与平方根方案（`PulpDivsqrt=0`）和多格式实现已知的舍入及不精确标志风险。固定源码和依赖版本，要求通过仿真、数值参考测试及项目的 [Yosys 流程](../synth/yosys/yosys.tcl)。`read_verilog -sv` 对 SystemVerilog 的支持有限，失败后考虑 Berkeley HardFloat。 | **FPnew 未通过综合入口，已采用 HardFloat**。CVFPU `e02e0ad8` 与 `common_cells` 1.40.0 的探测在 Yosys 0.68 解析 `fpnew_pkg.sv` 第 50 行时失败，未得到两种除法器的数值比较。HardFloat 与 SoftFloat 已锁定版本和哈希，结果见 [A5](#a5)。 |
| 仅为需要浮点退休信息的配置扩展[旁带接口](../nzea_sideband/src/)。外部模拟器支持需另行确认。按新 ISA 和 ABI 重编负载，IM 软浮点 ELF 不会自动使用 FPU。先比较等价算法和数值输出，改用 FSQRT 等算法变化须单列。 | **本地验证完成**。仅 F 配置增加 `fp_trace`。IM 和 IMF 分别重编，短程序输出逐位一致。尚无 remu 的 F 差分测试结果。 |

### 本地存储与时序

| 设计目标 | 当前状态 |
| --- | --- |
| Core 接口与存储布局解耦。在 [Tile](../nzea_tile/src/) 中用 [LiteBus、AddressMap](../nzea_rtl/src/bus/) 和 `SyncRam` 路由 32 KiB ITCM 和 16 KiB DTCM。再按 ELF 段、栈、数据占用和存储器实现成本定容。 | **可选配置已实现**。`--tcm true` 开启，默认关闭。ITCM 为 `[0x20000000, 0x20008000)`，DTCM 为 `[0x20008000, 0x2000c000)`。两个短程序可以放下，完整应用的容量需求仍待确认。 |
| 区分普通、本地、设备和读有副作用的地址区间。规定装载访问、复位内容、指令可见性、缓存旁路和仲裁。 | **已验证静态装载**。两个主端都能访问两块单端口 RAM，按轮转仲裁，支持字节写。复位清响应有效位并保留存储内容。软件从启动 RAM 复制，执行 FENCE 后进入尚未取过指的区域。未测在线改码和 FENCE.I。TCM 不分配缓存行，UART 与 I2C 标记为读有副作用。 |
| 保留可选缓存和外部存储。在争用下测量本地访问延迟并给出干扰上界，再判断确定性。按实际设备约定测中断进出、采样至计算及 PWM 锁存时刻。实测最大值不能证明 WCET。 | **部分完成**。已测平台 RAM、TCM 和同一存储体争用，开启缓存时控制器仍引入开销。已测 CLINT 和机械臂目标提交，尚无 DDR 干扰上界和物理 PWM 锁存数据。 |

## 实施顺序与验收条件

每个阶段都要保持先前的兼容矩阵。出现正确性回归时应停下修复。功能通过和性能改善分别判断，改变默认配置前须比较时序和面积。下文列出已有记录的覆盖范围，构建产物路径均相对于仓库根目录。

<a id="a0"></a>

### A0　可复现的 I/IM 基线

**验收条件**　生成四种 ISA，覆盖阻塞、队列和每种旁路策略。核查 ELF 的真实指令，保存跟踪和计数器。复现有代表性的 FOC 和机器人负载或说明差异。在改变行为前补齐依赖、停顿和恢复用例。

**基线已建立**　原 RV32IM 保存在 `build/a0/rv32im`。集成 F 之前的 62 组测试包括 48 个基本组合（四种 ISA × 深度 0/4 × 三种旁路 × 两种预测模式）、2 个额外深度和 12 个预测器用例。原始和迁移日志见 `build/a0/`，扩大矩阵的记录见 `build/ras/core-matrix.log`。[CoreSimTest](../nzea_core/test/src/CoreSimTest.scala) 包含依赖、反压和恢复用例。

**当前复测范围**　核查了四份 [issue_order.S](../crates/nzea/core/tests/asm/issue_order.S) 对应 ELF 的 `.text`。只有 IM 含四条 M 指令，只有 RV64 含 ADDW，均无压缩指令。下表固定 CQ4、执行旁路、双模 64/4，单位为周期。两个 I 配置各慢了 2 周期。集成 F 后尚未重跑全部 62 组。

| 版本 | RV32I | RV32IM | RV64I | RV64IM |
| --- | ---: | ---: | ---: | ---: |
| A0 | 55 | 104 | 58 | 138 |
| 当前工作树 | 57 | 98 | 60 | 132 |

RV32IM 的 `microbench [test]` 使用 `backend=nzea difftest=remu`，10 项全部通过。完整 IK 未跑完。与历史负载的差异和可比的短程序数据见 [A5](#a5)。

<a id="a1"></a>

### A1　描述并解析现有功能单元

**验收条件**　测试合法和非法计划、编码的确定性及端口形状。对照 A0 比较解码真值表和退休跟踪，确认未启用的硬件确实被裁剪。

**部分完成**　`ConfigTest` 通过 11 项，`DecodeTest` 通过 15 项。原版与当前 RV32IM 的 `Idu.sv` 逐字节相同。包含 A0 的五次 IM 短程序运行各有 42,925 条退休记录，记录内容一致。主要单元及可选端口已核查。完整资源规划、所有 ISA 的解码等价性和细粒度裁剪仍缺验证。

<a id="a2"></a>

### A2　带标签发射、记分牌、完成队列与副作用

**验收条件**　覆盖 RAW、WAW、同周期复用、反压、满队列、标签回绕、迟到响应、重定向、中断、MMIO 和 FENCE 排空。结果丢失、重复完成、转发过期值或错误路径产生副作用，任一情况均判失败。

**定向测试通过**　[发射测试](../crates/nzea/core/tests/core/issue_order.sv)和[队列测试](../crates/nzea/core/tests/core/queue_order.sv)覆盖依赖和队列边界。[fence_order.S](../crates/nzea/core/tests/asm/fence_order.S) 积压 32 笔写入，再检查第 33 笔及两次读。直连总线用时 152 周期，插入 DCache 用时 167 周期。[mem_order.S](../crates/nzea/core/tests/asm/mem_order.S) 中，中断和 MRET 分别发生在第 160 和 169 周期，最后一笔写应答在第 189 周期到达，FENCE 在第 192 周期退休。**剩余工作**　把队列模式下的加载格式化移回 LSU，并验证两种模式的加载结果一致。

<a id="a3"></a>

### A3　独立执行的乘法和除法

**验收条件**　乘法元数据随流水线传递，除法锁存输入。证明无依赖的 ADD 能在 MUL 完成前被接收，依赖指令能正确取值，最终按序退休。强制同时返回和取消，测启动间隔、周期、面积及关键路径。

**定向验收通过**　[长延迟结果测试](../crates/nzea/core/tests/core/long_result.sv) 连续三个周期启动乘法，每条在接收后三个时钟边沿返回，启动间隔为 1 周期。已覆盖独立 ADD、依赖消费者、返回冲突、DIV 保持及冲刷。仅加入带标签乘除法后，A0 表中 RV32IM 和 RV64IM 程序分别从 104、138 周期降至 103、137 周期。

在 icsprout55 H7CL 典型工艺角、2 ns 约束下，RV32IM 的单元面积从 60,642.68 降至 60,411.68，建立时间裕量从 +0.971 降至 +0.871 ns。`build/a3/NzeaCore.rpt` 的关键路径从寄存的部分积到乘积寄存器。后续加入提前恢复和同周期复用后，面积为 60,404.12，裕量为 +0.663 ns，关键路径移至取指地址到 BTB 读 PC。

<a id="a4"></a>

### A4　分支提前恢复与返回地址栈

**验收条件**　覆盖嵌套调用、间接跳转、误预测和同时发生的较老陷阱。检查每次恢复只重定向一次，分支分类统计损失周期并与 A0 对照。

**定向验收通过**　[分支恢复](../crates/nzea/core/tests/asm/branch_recovery.S)、[中断竞争](../crates/nzea/core/tests/asm/branch_irq.S)、[RAS 提示](../crates/nzea/core/tests/asm/ras_hints.S)和[栈边界测试](../crates/nzea/core/tests/core/ras_order.sv)已覆盖上述情形。下表为同一 RV32IM 短程序全程累计损失周期，统计误预测指令首次执行到正确后继执行之间的周期，不含两端。程序中没有协程跳转。

| 双模预测器（PHT/BTB） | 条件分支 | 普通 JAL | 普通 JALR | 调用 | 返回 | 全程周期 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A0 64/4 | 21,278 | 1,351 | 4,403 | 5,381 | 5,347 | 85,044 |
| 当前 64/4 | 15,170 | 965 | 3,145 | 3,810 | 3,805 | 77,480 |
| 64/16 | 12,200 | 835 | 2,190 | 3,810 | 3,805 | 73,425 |
| 64/16 + RAS8 | 12,200 | 835 | 2,190 | 3,810 | 2,940 | 72,561 |
| 128/16 + RAS8 | 12,240 | 820 | 2,195 | 3,810 | 2,940 | 72,591 |

固定 64/16 后加 RAS8，返回误预测由 761 次降到 588 次。独立的 [ras_calls.S](../crates/nzea/core/tests/asm/ras_calls.S) 从 10 次降到 2 次，总耗时从 239 降到 199 周期。扩大 PHT 后短程序反而多用 30 周期，暂保留原默认值。

<a id="a5"></a>

### A5　验证 FP32 单元并集成 RV32IMF

**验收条件**　独立 IP 可以提前验证。用参考实现检查特殊值、次正规数、舍入、标志、转换和融合乘加，另测指令取消。核查退休状态，按相同的数值容差比较重编后的控制负载。

- **独立单元通过**　`just test-fp32` 使用 HardFloat Release 1 与 SoftFloat 3e，[数值测试](../crates/nzea/core/tests/fp32/check.nu)通过 62,336 个向量，另测响应受阻和取消。本轮独立单元面积为 19,709.76，2 ns 下建立和保持裕量分别为 −0.070 和 +0.072 ns。
- **退休验证通过**　`just test-fp-retire` 检查 [43 个有序浮点事件](../crates/nzea/core/tests/asm/fp_retire.S)、4 次非法指令陷阱、错误路径抑制，以及 FDIV 写入 `f25` 同周期的定时中断。处理程序可读到结果，MRET 后能读到累计标志。CQ4 用时 1,614 周期，阻塞模式加 64/16 和 RAS8 用时 1,613 周期。
- **集成 Core 通过 520 MHz**　RV32IMF Core 面积从 93,497.60 增至 96,500.88。1.923 ns 下建立和保持裕量分别为 +0.011 和 +0.067 ns。关键路径从浮点转整数的大小判定到结果寄存器第 19 位。报告见 `build/core/yosys/riscv32imf/synth/NzeaCore.rpt`。没有外部 F 差分或完整 ISA 一致性结论。

**控制负载对照**　`just test-control` 用 Clang 21.1.8、`-O2 -ffp-contract=off` 分别为 RV32IM/ilp32、RV32IMF/ilp32f 编译[相同源码](../crates/nzea/core/tests/control/step.cpp)。指令和数据均为单周期响应，无缓存。六次运行的 56 个输出字均与主机参考逐位一致。下表为去掉首次预热后各 3 步的最小和最大周期，原始记录见 `build/control/summary.json`。

| 配置（均为 64/4） | FOC 计算段 | 机器人接触力、传感器滞后和位移计算段 |
| --- | ---: | ---: |
| A0 RV32IM | 12,168–12,359 | 8,836–9,732 |
| 当前 RV32IM | 10,979–11,188 | 8,186–9,035 |
| 当前 RV32IMF | 1,631–1,633 | 1,365–1,418 |

FOC 保留原平方根迭代，计时排除输入生成和校验和。机器人片段中两种 ISA 均用 14 次牛顿迭代替换库平方根，没有单独为 F 版改用 FSQRT。该实验不含 IK、物理 I/O 或世界仿真。按示例的 50 MHz、20 kHz 计算，最慢的 IMF FOC 样本用时 32.66 µs，余下 867 周期供调度、采样和输出使用。真实闭环能否满足期限仍待验证。

<a id="a6"></a>

### A6　Tile 本地存储器

**验收条件**　验证映像布局、地址边界、指令可见性及缓存旁路。同一程序分别放在外部存储和本地存储中，比较冷启动、预热和争用时的步长分布。

**功能和短程序测量已完成**　`just test-tcm` 使用同一份 RV32I [步进程序](../crates/nzea/core/tests/asm/tcm_step.S)。每步有三组存在依赖的读、加、写和一次屏障。数据已预置，首步包含冷取指。每种配置随后测 8 步，争用列统计全部 9 步中指令与数据同时请求 ITCM 的周期数。RAM 为平台同步 RAM 模型，实际 DDR 延迟仍未知。

| 缓存 | 代码 / 数据 | 首步周期 | 预热后每步周期 | 预热后总周期 | 争用周期 |
| --- | --- | ---: | ---: | ---: | ---: |
| 默认 | RAM / RAM | 283 | 55–75 | 466 | 0 |
| 默认 | ITCM / DTCM | 155 | 113–123 | 914 | 0 |
| 默认 | ITCM / ITCM | 155 | 113–123 | 914 | 0 |
| 关闭 | RAM / RAM | 231 | 220–231 | 1,771 | 0 |
| 关闭 | ITCM / DTCM | 62 | 48–62 | 398 | 0 |
| 关闭 | ITCM / ITCM | 64 | 49–64 | 407 | 72 |

关闭缓存时，分开使用 ITCM 和 DTCM 的实测步长最短。开启缓存时，预热后的 RAM 命中路径更快。IM 和 IMF 控制程序的代码段分别为 29,280 和 2,200 字节，观测到的最深栈写入分别在初始栈指针下方 132 和 60 字节，不能据此推断完整应用的栈上界。

**实现成本与缺口**　无缓存 Tile 使用 6 个 8192 × 32 SRAM 宏，平台 RAM 占 4 个，两个 TCM 各占 1 个，DTCM 有一半容量未使用。总面积 1,025,037.38。2 ns 下 Core 建立和保持裕量为 −0.917/−0.199 ns，RAM 为 +1.250/−0.205 ns。报告见 `build/tcm/direct/synth/NzeaTile.rpt`。带缓存的 TCM 综合在 ABC 阶段达到 60 秒上限，缺少完整时序数据，现有对照无法分离 TCM 的净成本。

<a id="a7"></a>

### A7　中断响应与控制设备时限

**验收条件**　依据实际设备要求，在观测到的最强干扰下测量事件至中断处理、采样至输出的延迟。记录超期次数及仍无上界的延迟来源。

**CLINT 测量通过**　[定时中断测试](../crates/nzea/core/tests/asm/tcm_irq.S)在加载循环中每种配置触发 8 次中断，6 种配置共 48 次均正确返回。下表前三项延迟从 MTIP 上升沿算起，最后一项从 MRET 退休算到下一条正常指令退休，单位为周期。

| 缓存 | 代码 / 数据 | 进入陷阱 | 处理程序首条退休 | MRET 退休 | 返回后恢复 |
| --- | --- | ---: | ---: | ---: | ---: |
| 默认 | RAM / RAM | 0–18 | 10–42 | 20–75 | 9–13 |
| 默认 | ITCM / DTCM | 0–14 | 31–45 | 55–69 | 32–41 |
| 默认 | ITCM / ITCM | 0–14 | 31–45 | 55–69 | 32–41 |
| 关闭 | RAM / RAM | 0–29 | 23–54 | 56–87 | 22–41 |
| 关闭 | ITCM / DTCM | 0–2 | 10–13 | 17–20 | 10–13 |
| 关闭 | ITCM / ITCM | 0–3 | 10–14 | 17–21 | 10–13 |

**原七轴负载的通信已测，8 个路点时超期**　现有设备链路包含运动命令、扫描和机械臂三个 I²C 主控。remu 的 `remu_app/bins/robot_arm/src/main.rs` 定义 `TICK_MS = 16`，50 MHz 下每帧预算为 800,000 周期。`just test-arm-io` 在无缓存 RV32I Tile 上运行[设备访问程序](../crates/nzea/core/tests/asm/arm_io.S)，使用 400 kHz I²C 主控、CLINT 和 DTCM。[测试环境](../crates/nzea/tile/tests/arm_io.cpp)在 DPI 边界提供固定输入，核查寄存器访问顺序和数据。程序读取 64 个距离值，每隔 8 个取一个作为测试输出，写入 7 个关节目标和 1 个夹爪目标，再发送 `ARM COMMIT`。

**2026 年 12 月 17 日校准。** remu 在 `41dac3b` 切换到六轴 Lois 加夹爪，控制周期仍为 16 ms。现有 `arm_io.cpp` 断言每帧写入 8 个目标。下表保留原七轴负载的测量值，Lois 的 7 个目标通道须另测，当前无法据此判定 Lois 是否超期。差分与重放的覆盖范围见 [remu 需求](remu-requirements.md)。

| 路点数 | 接收 SEQ 请求至 COMMIT | 首次采样至 COMMIT | 末次采样至 COMMIT | 距 16 ms 的余量（周期） | 超期帧 / 实测帧 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 608,236 | 588,034 | 67,559 | +191,764 | 0/1 |
| 8 | 813,364 | 588,034 | 67,559 | −13,364 | 1/1 |

采样点取扫描设备在 I²C 转向时的 DPI 读事件，输出点取设备端收到 `ARM COMMIT`。首次采样后第 4,630 周期，加载首个距离值的指令退休。完成整轮扫描后，第 525,146 周期首次从 DTCM 重新读取该值用于输出。两次实验中，定时中断都发生在不可撤销的设备读取期间，从 MTIP 到陷阱用了 7,774 周期，到处理程序首条指令退休用了 7,795 周期。已修复单次地址应答期间重复调用 DPI 读函数的问题，每笔事务从 125 次调用降到 1 次。日志见 `build/tcm/arm/arm_io-{0,8}.log`。

**尚未验收**　设备模型以目标提交为输出边界，没有暴露电机 PWM 锁存事件。8 路点样本仅通信就超期 267.28 µs。0 路点样本的余量还要容纳感知、IK 和遥测。两组均未运行 MuJoCo，外部响应停顿、跨时钟域延迟、其他中断相位和完整应用耗时都没有已证上界。两帧数据无法估计长期超期率。

## 复用与测量规范

| 要求 | 执行现状 |
| --- | --- |
| **生成**。沿用[现有命令](../justfile)、[Elaborate](../nzea_rtl/src/Elaborate.scala)、CIRCT 降级、`DumpRegistry` 和 `FileList`。候选设计分目录输出，覆盖带观测逻辑的仿真流程及无仿真桥的综合流程。避免为单个 FU 另建构建系统。 | 已沿用原流程。A0、预测器、浮点和 TCM 实验分目录保留产物。 |
| **本地验证**。使用 uTest 和 [TestFlow](../nzea_rtl/test/src/TestFlow.scala) 检查计划、解码和生成结构。参考 [BenchTimerSimTest](../nzea_device/test/src/BenchTimerSimTest.scala)，用 Icarus 和自检 SystemVerilog 测试台验证实际事务，端口检查只覆盖结构。 | 已有结构及事务测试，浮点和设备实验还使用了 Verilator。 |
| **程序验证**。扩展[汇编用例](../crates/nzea/core/tests/asm/)，覆盖依赖、分支、CSR 和除法。使用 [ELF 构建脚本](../crates/nzea/core/tests/asm/build-elf.nu)指定准确 ISA，核对机器码。通过独立 remu 环境中的提交和陷阱流做差分。 | 已核对四种 ISA 的定向 ELF。外部差分记录为 RV32IM 的 `microbench [test]`。浮点、TCM 和设备的结果来自本地自检。 |
| **诊断**。复现故障，用 [pulse](../crates/pulse/) 定位首笔分歧，缩成最小回归，修复后重跑。发射、重定向或退休语义变化时复核事件定义，只为实际查询添加模块本地事件文件。 | 已用波形核对同周期复用。设备重复读问题已有事务次数检查。 |
| **测量**。用 [StatScope 和统计模式](../nzea_rtl/src/stat/)区分原因，用 [BenchTimer](../nzea_device/src/devices/BenchTimer.scala) 界定步长。去掉预热并保留样本数、最小值、最大值、总和与直方图，用 [bench_cli](../crates/bench/cli/) 比较。分桶推算的百分位数须注明为估计值，整程 IPC 与步长分开。 | Tile 读取实际计时器。Core 短程序以计时器起止地址的写请求被接收为边界，由 [compare.nu](../crates/nzea/core/tests/control/compare.nu) 汇总，尚未接入 `bench_cli`。 |
| **对照**。记录版本、解析后的配置、编译器与参数、ELF 哈希、输入、内存拓扑与延迟、时钟假设、预热、样本数和实际差分模式。仅在条件可比时参考[历史评分表](../report/2026-11-20/bench-2026-11-19/)与 [Ibex 适配器](../subjects/ibex/)。 | 配置和哈希见[核心基线](../goal/core-baseline.md)。保留了 A0 的生成物。当前工作树尚未提交，仅凭基准提交无法重建全部修改。没有同条件的 Ibex 对照。 |
| **实现成本**。用[综合与时序流程](../synth/flow/sta.nu)分别检查 Core 和 Tile，保存 `synth_stat.txt`、时序报告、约束及存储器映射。综合比较周期数和可达频率。该流程不测功耗，上板构建、烧录和采集另行验证。 | 已有整数 Core、浮点 Core 和部分 Tile 的报告。仍缺带缓存 TCM 的完整报告、功耗和板级验证。 |

## 设计参考

下表列出原路线图的参考方向和本项目采用的范围。外部设计仅供参考，未进行同条件的横向评测。

| 参考 | 借鉴或评估方向 | 当前状态 |
| --- | --- | --- |
| XiangShan [FuConfig](https://github.com/OpenXiangShan/XiangShan/blob/kunminghu-v3/src/main/scala/xiangshan/backend/fu/FuConfig.scala) 和 [ExeUnitParams](https://github.com/OpenXiangShan/XiangShan/blob/kunminghu-v3/src/main/scala/xiangshan/backend/exu/ExeUnitParams.scala) | 根据声明的 FU 能力和资源生成硬件，保持顺序发射。 | 计划已描述操作和时序，资源推导仍不完整。 |
| CVA6 [scoreboard](https://github.com/openhwgroup/cva6/blob/master/core/scoreboard.sv) 和 [提交级](https://github.com/openhwgroup/cva6/blob/master/core/commit_stage.sv) | 分离写入者跟踪、执行完成和体系结构提交。 | 已由发射级、执行单元、CQ 和写回级分担。 |
| [CV32E40P 流水线](https://github.com/openhwgroup/cv32e40p/blob/master/docs/source/pipeline.rst) 和 [VexiiRiscv 执行单元](https://github.com/SpinalHDL/VexiiRiscv/blob/dev/src/main/scala/vexiiriscv/execute/ExecutionUnitElementSimple.scala) | 比较旁路时序、返回冲突和生成器对执行结构的选择。 | 已测本核的旁路策略和乘除法冲突。 |
| [CVA6-RT](https://arxiv.org/abs/2606.26177)、[CV32RT](https://arxiv.org/abs/2311.08320) 和 [SentryCore](https://arxiv.org/abs/2406.06546) | 分开评估可预测性、中断延迟、干扰和平均吞吐。 | 已测中断与存储争用，尚无最坏干扰上界。 |
| [ControlPULPlet](https://arxiv.org/abs/2410.15985) 和 [超标量设计评估](https://arxiv.org/abs/2505.24363) | 扩展设计前，比较端到端控制方案和增加发射宽度的代价。 | 已测计算段和设备通信，仍为单发射，未测多发射成本。 |
