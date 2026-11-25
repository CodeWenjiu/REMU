// 周报 · 2026-11-20（覆盖 11-07 至 11-20 两周）
// 编译：typst compile report/weekly-2026-11-20/main.typ

#let primary     = rgb("#1e4e79") // 主色：深海蓝
#let primary-lt  = rgb("#eaf2f8") // 浅蓝底
#let accent      = rgb("#d96b27") // 强调色：暖橙（用于高亮关键差距/问题）
#let accent-lt   = rgb("#fdf0e8")
#let good        = rgb("#217346") // 正向结果：森绿
#let good-lt     = rgb("#eaf5ef")
#let ink         = rgb("#1f2937") // 正文深灰
#let muted       = rgb("#64748b") // 次要说明灰
#let border      = rgb("#cbd5e1")
#let bg-card     = rgb("#f8fafc")

#set page(
  width: 280mm,
  height: 157.5mm,
  margin: (x: 16mm, y: 14mm),
  fill: rgb("#ffffff"),
  header: context {
    if counter(page).get().first() > 1 {
      set text(size: 8.5pt, fill: muted)
      grid(
        columns: (1fr, auto),
        [控制回路延迟基准 · 双周工作汇报],
        [2026-11-07 – 11-20],
      )
      v(-2mm)
      line(length: 100%, stroke: 0.4pt + border)
    }
  },
  footer: context {
    if counter(page).get().first() > 1 {
      set text(size: 8.5pt, fill: muted)
      grid(
        columns: (1fr, auto),
        [第 #counter(page).display() 页],
      )
    }
  },
)

#set text(font: ("Noto Sans CJK SC", "DejaVu Sans"), size: 10.5pt, fill: ink)
#set par(leading: 0.6em)
#show raw: set text(font: ("DejaVu Sans Mono", "Noto Sans CJK SC"), size: 9pt)

// 一级标题样式（自动分页 + 左侧色条）
#show heading.where(level: 1): it => {
  pagebreak(weak: true)
  v(1mm)
  block(
    inset: (left: 3.5mm, top: 1.2mm, bottom: 1.2mm),
    stroke: (left: 3.5pt + primary),
    text(size: 19pt, weight: "bold", fill: primary)[#it.body]
  )
  v(3.5mm)
}

// 通用卡片组件
#let card(title: none, body, fill: bg-card, stroke-c: border, title-c: primary, height: auto) = block(
  width: 100%,
  height: height,
  inset: 3.2mm,
  radius: 2.5mm,
  fill: fill,
  stroke: 0.6pt + stroke-c,
)[
  #if title != none {
    text(size: 10pt, weight: "bold", fill: title-c)[#title]
    v(1.3mm)
  }
  #body
]

// 顶部大数字 KPI 卡
#let kpi(num, unit, title, desc, color: primary, bg: primary-lt) = block(
  width: 100%,
  height: 32mm,
  inset: 3.8mm,
  radius: 2.5mm,
  fill: bg,
  stroke: 0.6pt + color.lighten(55%),
)[
  #text(size: 21pt, weight: "bold", fill: color)[#num]
  #h(1mm)
  #text(size: 10pt, weight: "bold", fill: color)[#unit]
  #v(1.5mm)
  #text(size: 10pt, weight: "bold", fill: ink)[#title]
  #v(1mm)
  #text(size: 8.5pt, fill: muted)[#desc]
]

// 纯 Typst 横向条形图组件
#let bar-row(label, val-text, ratio, color: primary, note: none) = {
  grid(
    columns: (42mm, 1fr, 48mm),
    gutter: 3mm,
    align: horizon,
    text(size: 9.5pt, weight: "bold")[#label],
    block(width: 100%, height: 6.5mm, fill: rgb("#eef2f6"), radius: 1.5mm)[
      #block(width: ratio * 100%, height: 100%, fill: color, radius: 1.5mm)
    ],
    [
      #text(size: 9.5pt, weight: "bold", fill: color)[#val-text]
      #if note != none {
        h(1.5mm)
        text(size: 8pt, fill: muted)[#note]
      }
    ]
  )
  v(1.8mm)
}

// 简洁表格样式
#let clean-table(columns: auto, ..args) = table(
  columns: columns,
  inset: (x: 2.8mm, y: 1.5mm),
  stroke: (x, y) => if y == 0 {
    (bottom: 1pt + primary, top: 0.5pt + border)
  } else {
    (bottom: 0.4pt + rgb("#e2e8f0"))
  },
  fill: (x, y) => if y == 0 { primary-lt } else if calc.odd(y) { white } else { bg-card },
  ..args
)

// ================================================================
// 第 1 页：深色主视觉封面
// ================================================================
#set page(fill: primary, margin: 22mm)
#set text(fill: white)

#v(16mm)
#block(
  fill: white.transparentize(85%),
  inset: (x: 3.5mm, y: 1.5mm),
  radius: 1.5mm,
  text(size: 10pt, weight: "bold", tracking: 1pt)[双周汇报 · 2026.11.07 – 11.20]
)
#v(6mm)
#text(size: 34pt, weight: "bold")[控制回路的延迟基准]

// 恢复白底页面设置
#set page(fill: white, margin: (x: 16mm, y: 14mm))
#set text(fill: ink)

// ================================================================
// 第 2 页：核心结论（一页看懂这两周干了啥）
// ================================================================
= 两周的产出：一套能重复使用的基准

#v(5mm)

#grid(
  columns: (1.15fr, 1fr),
  gutter: 6mm,
  card(title: "问题", fill: bg-card)[
    判断一处 RTL 改动快了多少，需要统一的负载、边界和口径，否则分不清快慢来自核本身还是外设与存储。

    两周里做了三件事：
    - *测量是 RTL 外设*：`BenchTimer` 挂在总线上，两次普通存储划定区间；仿真和上板用同一份硬件；
    - *边界固定*：所有被测设计暴露同样的顶层（`clock` / `reset`），两条总线在内部接仿真器的替身；外部核加一层 shim 就能跑同一份 ELF；
  ],
  card(title: "第一批数据", fill: primary-lt, stroke-c: primary.lighten(50%))[
    50 MHz 理想内存下跑机械臂控制程序：
    - `core` 每步 *102.6 万拍*；
    - `Ibex` 每步 *94.4 万拍*，少 8%。

    原因：计数器显示 43% 的分支预测错，查配置发现 BTB 只有 4 项。扩到 256 项后，每步降到 *90.2 万拍*，比 Ibex 快 *4.4%*。
  ]
)

// ================================================================
// 第 3 页：测试原理（怎么测才算公平？）
// ================================================================
= 测什么，怎么保证可比

#text(size: 10.5pt, fill: muted)[
  测的是一个控制步的耗时。负载在每步首尾各写一次计时器寄存器：
]
#v(3mm)

// 流程图
#grid(
  columns: (1fr, auto, 1fr, auto, 1fr, auto, 1fr, auto, 1fr),
  gutter: 2mm,
  align: horizon,
  card(fill: accent-lt, stroke-c: accent, height: 22mm)[
    #align(center)[
      #text(weight: "bold", fill: accent)[1. 写 START] \
      #text(size: 8.5pt)[发一条普通 MMIO 写\ 硬件计数器清零开跑]
    ]
  ],
  text(size: 14pt, fill: muted)[→],
  card(height: 22mm)[
    #align(center)[
      #text(weight: "bold")[2. 读传感器] \
      #text(size: 8.5pt, fill: muted)[读取各关节角度与状态]
    ]
  ],
  text(size: 14pt, fill: muted)[→],
  card(height: 22mm)[
    #align(center)[
      #text(weight: "bold")[3. 运动学解算] \
      #text(size: 8.5pt, fill: muted)[逆解 (IK) / 轨迹规划]
    ]
  ],
  text(size: 14pt, fill: muted)[→],
  card(height: 22mm)[
    #align(center)[
      #text(weight: "bold")[4. 下发指令] \
      #text(size: 8.5pt, fill: muted)[发送电机控制扭矩/目标]
    ]
  ],
  text(size: 14pt, fill: muted)[→],
  card(fill: accent-lt, stroke-c: accent, height: 22mm)[
    #align(center)[
      #text(weight: "bold", fill: accent)[5. 写 STOP] \
      #text(size: 8.5pt)[发一条普通 MMIO 写\ 锁存本轮总耗时拍数]
    ]
  ],
)

#v(5mm)

#grid(
  columns: (1fr, 1fr),
  gutter: 6mm,
  card(title: "BenchTimer 记什么")[
    一个 32 字节窗口（`0x0020_0000`），37 个普通只读计数器：
    - *5 个聚合量*：步数、最近一步、最长、最短、累计；
    - *32 个对数桶*：第 `i` 个桶数落在 $[2^i, 2^{i+1})$ 拍的步数；分辨率就是一个桶宽，只能粗看长尾；
    - *延迟抵消*：START 和 STOP 走同一条路径，它们自己的延迟在差值里抵消。
  ],
  card(title: "同表条件", fill: bg-card)[
    记分卡记录下列字段：
    1. *同一份 ELF*：外部核通过 shim 跳到 `0x8000_0000`，不单独重编；
    2. *同一访存模型*：1 拍理想内存（`ideal`）与 230 ns DDR（`c1-ddr`）分开统计；
    3. *同一时间基准*：丢弃复位后第 1 步；`mtime` 由 RTL 分频产生，不再由宿主机时间回答。
  ]
)

// ================================================================
// 第 4 页：实测数据对比（可视化）
// ================================================================
= 第一批数据

#grid(
  columns: (1.35fr, 1fr),
  gutter: 7mm,
  card(title: "每步拍数（50 MHz，越短越好）")[
    #v(2mm)
    #bar-row("Ibex (仅核)", "943,871 拍", 0.236, color: good, note: "18.9 ms (53.0 Hz)")
    #bar-row("core (自研基线)", "1,025,898 拍", 0.257, color: primary, note: "20.5 ms (48.7 Hz)")
    #bar-row("tile (带Cache子系统)", "1,810,231 拍", 0.453, color: primary.lighten(20%), note: "36.2 ms (27.6 Hz)")
    #bar-row("tile-nocache (关Cache)", "3,989,844 拍", 1.000, color: accent, note: "79.8 ms (12.5 Hz)")
    #v(2mm)
    #text(size: 8.5pt, fill: muted)[
      注：连续跑 8 个有效控制步（第 1 步预热已丢弃），同一份 `robot_arm` ELF。
    ]
  ]
)

#v(4mm)

// 底部微基准简表
#clean-table(
  columns: (2.2fr, 1fr, 1fr, 2.5fr),
  table.header([*微基准（1000 次循环）*], [*core*], [*Ibex*], [*说明*]),
  [`addi` + 条件跳转（纯计算循环）], [*2,023 拍*], [4,001 拍], [core 1 拍/指令；Ibex 每个 taken 分支 2 拍],
  [`lw` / `sw` 访存循环], [*3,032 拍*], [6,001 拍], [理想内存下 core 快一倍],
  [`mul` 乘法等 7 条指令混合循环], [*6,037 拍*], [11,500 拍], [core 约 6.0 拍/迭代],
)

// ================================================================
// 第 5 页：根因定位（为什么 core 会慢 8%？）
// ================================================================
= 为什么 core 在整段程序上慢 8%

#grid(
  columns: (1.35fr, 1fr),
  gutter: 7mm,
  [
    #card(title: "A/B：只改分支预测器")[
      #text(size: 9.5pt)[
        #clean-table(
        columns: (1.95fr, 0.75fr, 1fr, 1.15fr),
        table.header([*分支预测器配置*], [*CPI*], [*误预测次数*], [*单步平均拍数*]),
        [PHT 64 / BTB 4（原基线）], [1.289], [355,633], [1,025,900],
        [PHT 1024 / BTB 4（只扩方向表）], [1.289], [355,633], [1,025,900],
        [PHT 64 / BTB 256（只扩目标表）], [1.135], [145,199], [*902,388*],
        [PHT 1024 / BTB 256（全扩容）], [*1.121*], [*129,027*], [*891,244 (-13%)*],
        [完全关闭分支预测器], [1.581], [692,589], [—],
        )
      ]
      #v(2mm)
      #text(size: 8.5pt, fill: muted)[
        统计口径：完整运行 800 万条指令；每次改配置后重新生成 RTL、重建仿真模型再跑。
      ]
    ]
  ],
  [
    #card(title: "原因", fill: good-lt, stroke-c: good.lighten(50%), title-c: good)[
      *1. 不在方向，在目标*
      84% 的分支是 taken（循环回边）。只把方向表从 64 扩到 1024，各项数字不变。

      #v(2mm)
      *2. BTB 只有 4 项*
      循环嵌套稍深就会把旧目标挤掉。扩到 256 项后，误预测从 35.6 万降到 14.5 万（*−59%*）。

      #v(2mm)
      *3. Ibex 为什么不受影响*
      Ibex 没有预测器，每个 taken 分支固定付 2 拍、不重填前端；core 猜错一次约 *5.9 拍*。只扩 BTB 就降到 *90.2 万拍*，比 Ibex（94.4 万拍）快 *4.4%*；方向表一起扩是 89.1 万拍，整次运行少花 134 万拍。
    ]
  ]
)

// ================================================================
// 第 6 页：工程进展与工具链重构
// ================================================================
= 工具链与外部核接入

#grid(
  columns: (1fr, 1fr),
  gutter: 6mm,
  card(title: "1. 三段式工具链")[
    统计结果过去由仿真器自己算、自己打印，换个输出格式就要改仿真器。现在分三步：
    - *`remu`*：跑硬件，结束时把结果写成 `remu-stat/1` 的 JSON，不与串口输出混流；
    - *`bench collect`*：把原始 JSON 收成带运行条件标签的记分卡（`*.score.json`）；
    - *`bench plot`*：把多份记分卡画成对比图和直方图（SVG）；
    - *工程整理*：`bench`、`pulse`、`probe` 收进一个 Cargo workspace，依赖版本集中管理，中间产物只剩一份。
  ],
  card(title: "2. 接入 Ibex")[
    外部核的契约在 `subjects/`：顶层只有 `clock` 和 `reset`，内部接总线替身和计时器。
    - *启动地址*：Ibex 复位到 `boot_addr + 0x80`，平台入口是 `0x8000_0000`。shim 把复位后第一次取指换成一条跳到入口的指令，负载不用重新链接，三者跑同一份 ELF；
    - *确定性*：`core` 和 `Ibex` 各跑两次，37 个计数器逐字节相同；手算的 4001 / 8001 拍与仿真一致。
  ]
)

#v(4mm)
#card(fill: primary-lt, stroke-c: primary.lighten(50%))[
  #text(weight: "bold", fill: primary)[两周的提交：]
  #text(size: 10pt)[
    `nzea` 拆分 `clockHz` 与 `timeHz` 两个速率 · 删除专用 bench 顶层统一走 `--target core/tile` · 实现 32 桶对数直方图 · 接入 Ibex；
    `remu` 支持 `stat json` 独立落盘 · 支持 `--sim-opt target=` 统一加载外部核 · 透传 Cache 开关配置。
  ]
]
