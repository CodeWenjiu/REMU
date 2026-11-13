// 周报 · 2026-11-13
// 编译：typst compile report/weekly-2026-11-13/main.typ

#let accent = rgb("#2f6f9f")
#let accent-soft = rgb("#eaf1f7")
#let ink = rgb("#1b2430")
#let muted = rgb("#6b7280")
#let rule-c = rgb("#dfe3e9")
#let warn = rgb("#a3562a")
#let good = rgb("#2f7d57")
#let panel = rgb("#f4f7fa")

#set page(
  width: 280mm,
  height: 157.5mm,
  margin: (x: 16mm, y: 13mm),
  fill: rgb("#fcfcfe"),
  footer: context [
    #set text(size: 8.5pt, fill: muted)
    #grid(
      columns: (1fr, auto),
      [周报 · 2026-11-13],
      [#counter(page).display()],
    )
  ],
)

#set text(font: ("Noto Sans CJK SC", "DejaVu Sans"), size: 12pt, fill: ink)
#set par(leading: 0.62em)
#show raw: set text(font: ("DejaVu Sans Mono", "Noto Sans CJK SC"), size: 8.8pt)

#show heading.where(level: 1): it => [
  #pagebreak(weak: true)
  #text(size: 20pt, weight: "bold", fill: accent)[#it.body]
  #v(1.6mm)
  #line(length: 100%, stroke: 0.7pt + rule-c)
  #v(4.5mm)
]

#let kpi(value, label, note: none, height: 26mm) = block(
  width: 100%,
  height: height,
  inset: 3.2mm,
  radius: 2mm,
  fill: panel,
  stroke: 0.5pt + rule-c,
)[
  #text(size: 19pt, weight: "bold", fill: accent)[#value]
  #v(1.2mm)
  #text(size: 9.5pt)[#label]
  #if note != none {
    v(0.8mm)
    text(size: 8.2pt, fill: muted)[#note]
  }
]

#let tbody() = (
  inset: (x: 2.2mm, y: 1.7mm),
  stroke: (x, y) => if y == 0 { (bottom: 0.8pt + rule-c) } else { (bottom: 0.35pt + rgb("#eceff3")) },
)

// ---------------------------------------------------------------- 封面

#v(28mm)
#text(size: 11pt, fill: muted)[每周汇报]
#v(3mm)
#text(size: 33pt, weight: "bold")[控制回路的延迟基准]
#v(4mm)
#line(length: 60mm, stroke: 1.4pt + accent)
#v(5mm)
#text(size: 13pt, fill: muted)[2026-11-13 · 本周进展]

// ---------------------------------------------------------------- 结论

= 本周结论

#grid(
  columns: (1fr, 1fr, 1fr, 1fr),
  gutter: 4mm,
  kpi([1.80M], [tile 上每个控制步的拍数], note: [robot_arm，28 步均值]),
  kpi([27.7 Hz], [折算控制频率], note: [50 MHz ÷ 1.80M 拍]),
  kpi([2.21×], [关掉 cache 的代价], note: [同负载 1.80M → 3.99M 拍]),
  kpi([2 拍], [null 的固定开销], note: [tile：循环 + 两次 timer 写]),
)

#v(7mm)
#text[
  这周把控制步的延迟做成了可测量、可复现的流程：测量装置是 RTL 外设，访问路径按板上实测值标定，
  负载有固定步长和自检。tile 上每步 1.80M 拍；关掉 cache 后 3.99M 拍；null 的固定开销 2 拍。
]

#v(4mm)
#text[
  下一步先补齐对象矩阵，再把第三方核和公开基准接进同一套装置。
]

// ---------------------------------------------------------------- 为什么

= 为什么需要新的基准

#grid(
  columns: (1fr, 1fr),
  gutter: 8mm,
  [
    #text(size: 10.5pt, fill: muted)[已有的三个局部标准]
    #v(2mm)
    #table(
      columns: (1.25fr, 1.2fr, 1.4fr),
      ..tbody(),
      table.header([*标准*], [*对象*], [*缺什么*]),
      [RobotPerf], [ROS 2 计算图], [控制节点算力；闭环延迟未覆盖],
      [MLPerf Automotive], [车载感知推理], [只覆盖感知，不覆盖控制],
      [MLPerf Tiny / Embench / CoreMark], [MCU / 嵌入式核], [芯片级，不覆盖平台与闭环],
    )
  ],
  [
    #block(fill: panel, radius: 1.5mm, inset: 3mm, width: 100%)[
      #text(size: 10pt)[
        RobotPerf 规范原文：*“There are no globally accepted industry standards for benchmarking
        robotic systems.”* 最接近标准化的 EUROBENCH 于 2022 年结项，没有推广到其他机器人。
      ]
    ]
    #v(2mm)
    #text(size: 8.5pt, fill: muted)[来源：robotperf/benchmarks README]
  ],
)

#v(5mm)
#grid(
  columns: (1fr, 1.15fr),
  gutter: 8mm,
  [
    #text(weight: "bold", fill: warn)[RobotPerf 控制类数据]
    #v(1.5mm)
    - 控制周期 10 Hz（100 ms）
    - 控制器计算 mean 0.08 ms、max 0.55 ms
    - 计算只占周期的 *0.08%*
  ],
  [
    #text(weight: "bold", fill: good)[本工作要测的内容]
    #v(1.5mm)
    - 同一个控制步，在不同计算机上的*延迟、抖动、带宽*
    - 折算成*控制频率*，与机械臂的物理周期对齐
    - 能接入第三方核，并且有公开锚点可对表
  ],
)

// ---------------------------------------------------------------- 测什么

= 测什么：一个控制步的延迟

#v(2mm)
#grid(
  columns: (1fr, 1fr, 1fr, 1fr, 1fr),
  gutter: 2.5mm,
  block(fill: accent-soft, radius: 1.5mm, inset: 2.5mm, width: 100%)[
    #text(weight: "bold")[START]
    #v(1mm)
    #text(size: 9pt)[普通 MMIO 写]
  ],
  block(fill: panel, radius: 1.5mm, inset: 2.5mm, width: 100%)[
    #text(weight: "bold")[读传感器]
    #v(1mm)
    #text(size: 9pt)[扫描 / 角度 / 状态]
  ],
  block(fill: panel, radius: 1.5mm, inset: 2.5mm, width: 100%)[
    #text(weight: "bold")[计算]
    #v(1mm)
    #text(size: 9pt)[IK / 规划 / 校验]
  ],
  block(fill: panel, radius: 1.5mm, inset: 2.5mm, width: 100%)[
    #text(weight: "bold")[下发]
    #v(1mm)
    #text(size: 9pt)[电机指令]
  ],
  block(fill: accent-soft, radius: 1.5mm, inset: 2.5mm, width: 100%)[
    #text(weight: "bold")[STOP]
    #v(1mm)
    #text(size: 9pt)[普通 MMIO 写]
  ],
)

#v(3mm)
#text(size: 9.5pt, fill: muted)[
  BenchTimer 只数 START 到 STOP 之间的对象时钟拍；`ns = 拍数 × 1e9 / clock_hz`。
]

#v(6mm)
#grid(
  columns: (1fr, 1fr),
  gutter: 8mm,
  [
    #text(weight: "bold")[主指标]
    #v(2mm)
    #table(
      columns: (1.3fr, 2fr),
      ..tbody(),
      [mean cycles/step], [每个控制步的平均拍数],
      [overrun], [平均拍数 ÷ 标称周期预算],
      [控制频率], [clock_hz ÷ 平均拍数],
      [jitter / p99], [v0.1 为 `null`，需要每步分布（v0.2）],
    )
  ],
  [
    #text(weight: "bold")[指标边界]
    #v(2mm)
    - IPC：衡量核的吞吐，与单个控制步的响应时间无关
    - 整机功耗：单独报告，不进入本表
    - 电机环：属于被控对象，不计入被测计算机
    - 跑分：每次结果都记录 ELF、参数、访存模型和测量模式
  ],
)

// ---------------------------------------------------------------- 装置

= 测量装置与契约

#grid(
  columns: (1fr, 1.1fr),
  gutter: 8mm,
  [
    #text(size: 10.5pt, fill: muted)[装置：一个普通 RTL 外设]
    #v(2mm)
    #table(
      columns: (auto, 1fr),
      ..tbody(),
      table.header([*偏移*], [*寄存器*]),
      [`+0x0`], [写 START：计数器清零并运行],
      [`+0x4`], [写 STOP：锁存区间并折叠进聚合量],
      [`+0x8`], [读 steps],
      [`+0xc`], [读 last interval],
      [`+0x10`], [读 max],
      [`+0x14`], [读 min],
      [`+0x18`], [读 sum],
    )
    #v(2mm)
    #text(size: 9pt, fill: muted)[
      窗口 `0x0020_0000`，32 字节；两种 flow 都构建；聚合量是普通 `stat_*`，不经过仿真器特殊通道。
    ]
  ],
  [
    #text(size: 10.5pt, fill: muted)[结果契约（v1）]
    #v(2mm)
    - *一个负载 = 一个 ELF + 一组参数*；换参数就是换负载
    - 自检：程序验证自己的结果，未通过不算
    - warmup：丢弃第一步；一次运行至少测 *16 步*
    - 单位是*对象时钟拍*；延迟用*纳秒*声明，按 `clock_hz` 折算
    - 同表条件：ELF/args、访存模型、`mode`、`difftest` 全部一致
    - `ideal` 访存单独成行，不与 `c1-ddr-typical` 并列
    - v0.1 的 `median` / `p99` / `jitter` 为 `null`（只有聚合量）
  ],
)

// ---------------------------------------------------------------- 数据

= 本轮数据

#grid(
  columns: (1fr, 1fr, 1fr, 1fr),
  gutter: 4mm,
  kpi([1.80M], [tile，cache 全开], note: [mean 拍/步]),
  kpi([27.7 Hz], [tile 的折算控制频率], note: [50 MHz ÷ 1.80M 拍]),
  kpi([3.99M], [tile，无 cache], note: [mean 拍/步]),
  kpi([2.25×], [tile 的 overrun], note: [无 cache 4.98×]),
)

#v(3mm)
#table(
  columns: (1.3fr, auto, auto, auto, 2fr),
  ..tbody(),
  table.header([*对象*], [*mean 拍/步*], [*overrun*], [*控制频率*], [*说明*]),
  [tile（4 KiB I\$/D\$，PLRU）], [1,802,839], [2.25×], [27.7 Hz], [基准平台],
  [tile，无 cache], [3,987,360], [4.98×], [12.5 Hz], [`--icache none --dcache none`],
)

#v(3mm)
#table(
  columns: (1.1fr, auto, 2.4fr),
  ..tbody(),
  table.header([*微基准*], [*tile*], [*读法*]),
  [`compute`], [188,447], [8192 次 ALU 循环],
  [`stream`], [68,609], [16 KiB 读改写，暴露存储路径],
  [`null`], [2], [固定开销下界，2 拍],
)

#v(2mm)
#text(size: 8pt, fill: muted)[
  28 步，共 24M 指令，1 步 warmup；50 MHz；230 ns；`difftest: full`。两档都超预算（800k 拍），`overrun` 是区分量。
]

// ---------------------------------------------------------------- 时间

= 确定性与时间基准

#grid(
  columns: (1.15fr, 1.5fr, 1.35fr),
  gutter: 6mm,
  [
    #text(size: 10.5pt, fill: muted)[时间源]
    #v(1mm)
    - `BenchTimer`
    - 负载的控制时间
    - `mtime` / CLINT
    - `HostTime`（桥接流专有）
  ],
  [
    #text(size: 10.5pt, fill: muted)[基准]
    #v(1mm)
    - 对象时钟拍（50 MHz）
    - 步序号 × 16 ms
    - RTL 10 MHz（50 MHz ÷ 5）
    - 主机单调纳秒，仅供交互
  ],
  [
    #text(size: 10.5pt, fill: muted)[用途]
    #v(1mm)
    - 测量区间
    - 驱动控制轨迹 / 算 deadline
    - 软件可见时间，仿真与上板用同一个计数基准
    - 唯一允许把主机时间给软件的窗口
  ],
)

#v(5mm)
#block(fill: rgb("#eef6f1"), radius: 1.5mm, inset: 3mm, width: 100%)[
  #text(weight: "bold")[当前状态]
  #v(1mm)
  - `robot_arm` 不再读主机墙钟：同一 ELF 两次运行的 timer 聚合量*逐字节相同*
  - 桥接流 CLINT 由 RTL 回答，仿真器不再用主机时间回答 `mtime`
]

// ---------------------------------------------------------------- 进展

= 本周工程进展

#grid(
  columns: (1fr, 1fr),
  gutter: 8mm,
  [
    #text(size: 10.5pt, fill: muted)[RTL 侧]
    #v(2mm)
    - CLINT 在桥接流由 RTL 回答（tile / core 两个顶层都接）
    - core 顶层增加 BenchTimer / CLINT 二选一路由
    - 契约与调研速记已归档
    - 验证：core yosys dump、tile/core dump、4 个模块单测、fpga compile
  ],
  [
    #text(size: 10.5pt, fill: muted)[仿真器侧]
    #v(2mm)
    - benchmark 改动已*全部回滚*，回到干净基线
    - 两份需求文档已写：仿真器侧、RTL 侧
    - 重做顺序：普通 dump / 时钟复位 / 统计 → CLINT + difftest → HostTime
    - tile 数据在统计重做后复跑
  ],
)

#v(4mm)
#block(fill: panel, radius: 1.5mm, inset: 2.5mm, width: 100%)[
  #text(size: 9.5pt)[
    *可复现性：* 本轮 tile 数据由 `BenchTimer` 与平台访存路径产生，这两个部件本周没有改动；
    结果记录 ELF 哈希、args、访存模型、`clock_hz` 与 difftest 模式。仿真器重做后按同一 ELF 复跑。
  ]
]

// ---------------------------------------------------------------- 下一步

= 下一步

#v(1mm)
#table(
  columns: (1.2fr, 1.7fr, 1.3fr),
  ..tbody(),
  table.header([*事项*], [*产出*], [*依赖 / 时间*]),
  [仿真器侧重做], [tile 配置复跑：带 cache / 无 cache / 无设备], [需求文档已就绪；1–2 天],
  [对象矩阵], [cache 配置、PLRU vs NMRU、无 cache 的完整对比], [1–2 天],
  [Ibex shim], [第三方核接入同一套 bench 对象], [数天；协议适配 + RVFI/commit trace],
  [外部锚点], [CoreMark / Embench cycles/iter，与公开数字同表], [1 天；唯一能真正横比的层],
  [上板验证], [同一 ELF 在板上读 timer 聚合量], [依赖板级外设窗口],
)


