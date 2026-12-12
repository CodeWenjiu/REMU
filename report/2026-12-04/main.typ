// 周报 · 2026-12-04（覆盖 11-23 至 12-04 两周）
// 编译：typst compile report/2026-12-04/main.typ

#let primary     = rgb("#1e4e79")
#let primary-lt  = rgb("#eaf2f8")
#let accent      = rgb("#d96b27")
#let accent-lt   = rgb("#fdf0e8")
#let good        = rgb("#217346")
#let good-lt     = rgb("#eaf5ef")
#let ink         = rgb("#1f2937")
#let muted       = rgb("#64748b")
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
        [真实机械臂负载 · 周报],
        [2026-11-23 – 12-04],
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
        [],
        [第 #counter(page).display() 页],
      )
    }
  },
)

#set text(font: ("Noto Sans CJK SC", "DejaVu Sans"), size: 12pt, fill: ink)
#set par(leading: 0.65em)
#show raw: set text(font: ("DejaVu Sans Mono", "Noto Sans CJK SC"), size: 10pt)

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

#let card(title: none, body, fill: bg-card, stroke-c: border, title-c: primary, height: auto) = block(
  width: 100%,
  height: height,
  inset: 3.2mm,
  radius: 2.5mm,
  fill: fill,
  stroke: 0.6pt + stroke-c,
)[
  #if title != none {
    text(size: 11pt, weight: "bold", fill: title-c)[#title]
    v(1.3mm)
  }
  #body
]

#let kpi(num, unit, title, desc, color: primary, bg: primary-lt) = block(
  width: 100%,
  height: 34mm,
  inset: 3.8mm,
  radius: 2.5mm,
  fill: bg,
  stroke: 0.6pt + color.lighten(55%),
)[
  #text(size: 24pt, weight: "bold", fill: color)[#num]
  #h(1mm)
  #text(size: 10.5pt, weight: "bold", fill: color)[#unit]
  #v(1.5mm)
  #text(size: 10.5pt, weight: "bold", fill: ink)[#title]
  #v(0.8mm)
  #text(size: 9pt, fill: muted)[#desc]
]

#let mini(num, unit, label) = block(
  width: 100%,
  inset: 3mm,
  radius: 2mm,
  fill: bg-card,
  stroke: 0.6pt + border,
)[
  #text(size: 16pt, weight: "bold", fill: primary)[#num]
  #text(size: 8.5pt, fill: muted)[ #unit]
  #v(0.8mm)
  #text(size: 8.5pt, fill: muted)[#label]
]

#let bar-row(label, val-text, ratio, color: primary, note: none) = {
  grid(
    columns: (44mm, 1fr, 52mm),
    gutter: 3mm,
    align: horizon,
    text(size: 10.5pt, weight: "bold")[#label],
    block(width: 100%, height: 6mm, fill: rgb("#eef2f6"), radius: 1.5mm)[
      #block(width: ratio * 100%, height: 100%, fill: color, radius: 1.5mm)
    ],
    [
      #text(size: 10.5pt, weight: "bold", fill: color)[#val-text]
      #if note != none {
        h(1.5mm)
        text(size: 8.5pt, fill: muted)[#note]
      }
    ]
  )
  v(1.6mm)
}

#let clean-table(columns: auto, ..args) = table(
  columns: columns,
  inset: (x: 2.8mm, y: 1.9mm),
  stroke: (x, y) => if y == 0 {
    (bottom: 1pt + primary, top: 0.5pt + border)
  } else {
    (bottom: 0.4pt + rgb("#e2e8f0"))
  },
  fill: (x, y) => if y == 0 { primary-lt } else if calc.odd(y) { white } else { bg-card },
  ..args
)

#let step(label) = block(
  width: 100%,
  inset: (x: 2.2mm, y: 1.8mm),
  radius: 1.5mm,
  fill: primary-lt,
  stroke: 0.6pt + primary.lighten(62%),
  align(center, text(size: 9pt, weight: "bold")[#label]),
)

#let arrow() = align(center, text(size: 12pt, fill: muted)[→])

#let stack-bar(parts, height: 9mm) = {
  let total = parts.fold(0.0, (a, p) => a + p.v)
  block(
    width: 100%,
    radius: 1.5mm,
    clip: true,
    grid(
      columns: parts.map(p => (p.v / total) * 1fr),
      gutter: 0pt,
      ..parts.map(p => block(width: 100%, height: height, fill: p.c)),
    ),
  )
}

#let legend(c, label, share) = grid(
  columns: (3.5mm, 1fr),
  gutter: 1.5mm,
  align: horizon,
  block(width: 2.5mm, height: 2.5mm, radius: 0.6mm, fill: c),
  text(size: 8.5pt)[#label #text(fill: muted)[#share]],
)

#let range-zoom(lo, mean, hi, axis-lo, axis-hi) = block(width: 100%, height: 17mm)[
  #let p(x) = (x - axis-lo) / (axis-hi - axis-lo) * 100%
  #place(top + left, dy: 7mm, block(width: 100%, height: 3.5mm, fill: rgb("#eef2f6"), radius: 1.75mm))
  #place(top + left, dx: p(lo), dy: 7mm, block(width: p(hi) - p(lo), height: 3.5mm, fill: accent, radius: 1.75mm))
  #place(top + left, dx: p(mean), dy: 5.5mm, block(width: 0.8mm, height: 7mm, fill: ink))
  #place(top + left, dx: 0%, dy: 0mm, text(size: 8.5pt)[min 832,508])
  #place(top + left, dx: 75.5%, dy: 0mm, text(size: 8.5pt)[mean 862,258])
  #place(top + right, dy: 0mm, text(size: 8.5pt)[max 868,529])
  #place(bottom + left, dy: 0mm, text(size: 7.5pt, fill: muted)[830k])
  #place(bottom + right, dy: 0mm, text(size: 7.5pt, fill: muted)[870k])
]

#let arm-schematic() = block(width: 50mm, height: 62mm)[
  #place(top + left, line(start: (6mm, 55mm), end: (6mm, 31.7mm), stroke: 2.4pt + primary))
  #place(top + left, line(start: (6mm, 31.7mm), end: (6mm, 9.6mm), stroke: 2.4pt + primary))
  #place(top + left, line(start: (6mm, 9.6mm), end: (11.8mm, 9.6mm), stroke: 2.4pt + primary))
  #place(top + left, line(start: (11.8mm, 9.6mm), end: (38.7mm, 3.8mm), stroke: 2.4pt + primary))
  #place(top + left, line(start: (38.7mm, 3.8mm), end: (44.8mm, 3.8mm), stroke: 2.4pt + primary))
  #place(top + left, line(start: (44.8mm, 3.8mm), end: (44.8mm, 11.3mm), stroke: 2.4pt + primary))
  #place(top + left, line(start: (1.5mm, 55mm), end: (10.5mm, 55mm), stroke: 2.4pt + primary))
  #place(top + left, dx: 4.7mm, dy: 30.4mm, circle(radius: 1.3mm, fill: white, stroke: 1.2pt + accent))
  #place(top + left, dx: 4.7mm, dy: 8.3mm, circle(radius: 1.3mm, fill: white, stroke: 1.2pt + accent))
  #place(top + left, dx: 10.5mm, dy: 8.3mm, circle(radius: 1.3mm, fill: white, stroke: 1.2pt + accent))
  #place(top + left, dx: 37.4mm, dy: 2.5mm, circle(radius: 1.3mm, fill: white, stroke: 1.2pt + accent))
  #place(top + left, dx: 43.5mm, dy: 2.5mm, circle(radius: 1.3mm, fill: white, stroke: 1.2pt + accent))
  #place(top + left, dx: 43.5mm, dy: 10mm, circle(radius: 1.1mm, fill: accent))
  #place(top + left, dx: 8.5mm, dy: 29.5mm, text(size: 7pt, fill: muted)[J1·J2])
  #place(top + left, dx: 6.5mm, dy: 12.5mm, text(size: 7pt, fill: muted)[J3])
  #place(top + left, dx: 12.5mm, dy: 12.5mm, text(size: 7pt, fill: muted)[J4])
  #place(top + left, dx: 30mm, dy: 0mm, text(size: 7pt, fill: muted)[J5·J6])
  #place(top + left, dx: 45.5mm, dy: 1.5mm, text(size: 7pt, fill: muted)[J7])
  #place(top + left, dx: 38mm, dy: 12.5mm, text(size: 7pt, fill: accent)[TCP])
  #place(top + left, dx: 0mm, dy: 56.5mm, text(size: 7pt, fill: muted)[base])
  #place(top + left, line(start: (29mm, 59.5mm), end: (43mm, 59.5mm), stroke: 1.2pt + muted))
  #place(top + left, dx: 31mm, dy: 55.5mm, text(size: 6pt, fill: muted)[0.2 m])
]

// ================================================================
// 封面
// ================================================================
#set page(fill: primary, margin: 22mm)
#set text(fill: white)

#v(10mm)

#text(size: 30pt, weight: "bold")[2026-12-04 周报]
#v(2mm)
#text(size: 11pt, fill: white.transparentize(32%))[2026.11.23 – 12.04 · nzea]

#v(10mm)
#line(length: 100%, stroke: 0.6pt + white.transparentize(70%))
#v(4mm)

#text(size: 10pt, weight: "bold", tracking: 1.5pt, fill: accent)[本期要点]
#v(3.5mm)

#grid(
  columns: (9mm, 1fr),
  row-gutter: 4.5mm,
  text(size: 10pt, weight: "bold", fill: accent)[01],
  text(size: 12pt)[*负载*：SERL 轴孔装配 + 完整阻抗/力闭环，862,258 拍/周期],
  text(size: 10pt, weight: "bold", fill: accent)[02],
  text(size: 12pt)[*关节*：ODrive FOC 12,561 拍/次，50 MHz 下 3.98 kHz],
  text(size: 10pt, weight: "bold", fill: accent)[03],
  text(size: 12pt)[*结构*：电机层定为 6 颗独立 MCU + 1 主控（形态 1）],
  text(size: 10pt, weight: "bold", fill: accent)[04],
  text(size: 12pt)[*remu*：多节点落地，7 个提交 / +2,084/−474 行 / 23 个新增测试],
  text(size: 10pt, weight: "bold", fill: accent)[05],
  text(size: 12pt)[*下一步*：全局虚拟时间 + chiplink，先做 2 节点 MVP],
)

#set page(fill: white, margin: (x: 16mm, y: 14mm))
#set text(fill: ink)

// ================================================================
// 一、接入的场景
// ================================================================
= 一、接入的场景

#grid(
  columns: (1.45fr, 1fr),
  gutter: 6mm,
  [
    #block(radius: 2.5mm, clip: true)[#image("assets/serl-peg.png", width: 100%)]
  ],
  card(title: "任务与落点")[
    - 机器人：Franka Emika Panda，7 轴；
    - 任务：把 peg 插入底板孔位；
    - 控制：策略给动作，底层 1 kHz 笛卡尔阻抗；
    - 力：`K_F_ext_hat_K` 前 3 项作为 `tcp_force` 进观测；
    - 落点：只替换 1 kHz 伺服层，策略与相机在大脑侧。
  ],
)

#v(3mm)

#align(center)[#image("assets/serl-robot-interfaces.png", width: 92%)]
#v(1mm)
#text(size: 8pt, fill: muted)[图源：`rail-berkeley/serl`（上：`docs/images/peg.png`；下：`docs/real_franka.md`）。左一是 1 kHz 控制器，也是我们替换的层。]

// ================================================================
// 机械臂与关节
// ================================================================
= 机械臂与关节

#grid(
  columns: (105mm, 1fr),
  gutter: 6mm,
  [
    #block(radius: 2.5mm, clip: true)[#image("assets/serl-franka-sim.png", width: 100%)]
    #v(1.5mm)
    #text(size: 8pt, fill: muted)[图源：`rail-berkeley/serl`，`docs/images/franka_sim.png`（MuJoCo 场景）。]
  ],
  [
    #grid(
      columns: (50mm, 1fr),
      gutter: 5mm,
      [
        #align(center)[#arm-schematic()]
        #v(1mm)
        #text(size: 8pt, fill: muted)[按 MJCF 画的 HOME 姿态侧视。]
      ],
      card(title: "链上有什么")[
        - 7 个转动关节、8 个连杆；
        - J1/J2、J5/J6 同轴心，图上重合；
        - 关节范围、质量、惯量来自 MJCF；
        - 一次 `update()` 算 FK、6×7 雅可比、8 连杆 RNEA、6×6 Cholesky。
      ],
    )
  ],
)

#v(4mm)

#card(title: "为什么会有零空间")[
  7 个关节做 6 维笛卡尔位姿，多出的 1 维是冗余；控制器用零空间项把关节拉回参考姿态。这也是后面 38% 开销的来源。
]

// ================================================================
// 接入的计算
// ================================================================
= 接入的计算

#card(title: "一次 1 kHz 更新")[
  #grid(
    columns: (1fr, auto, 1fr, auto, 1fr, auto, 1fr),
    gutter: 2mm,
    align: horizon,
    step("目标位姿 + 增益滤波"),
    arrow(),
    step("误差钳位 + 积分"),
    arrow(),
    step("J^T 任务力矩 + 零空间"),
    arrow(),
    step("重力/科氏 + 限幅"),
  )
]

#v(4mm)

#grid(
  columns: (1.1fr, 1fr),
  gutter: 6mm,
  card(title: "控制律")[
    #text(font: ("DejaVu Sans Mono", "Noto Sans CJK SC"), size: 8.5pt)[
      e = p - p_d（逐轴钳位） \
      tau_task = J^T(-K e - D J q_dot - Ki e_i) \
      tau_null = (I - J^T J^T+)(Kn qe - 2 sqrt(Kn) qe_dot) \
      tau = tau_task + tau_null + tau_g + tau_c \
      tau = tau_prev + clamp(tau - tau_prev, ±1)
    ]
  ],
  clean-table(
    columns: (1.45fr, 1fr),
    table.header([操作], [规模]),
    [FK], [7 关节、四元数],
    [雅可比], [6 × 7],
    [RNEA], [8 连杆，重力 + 科氏],
    [零空间], [6 × 6 Cholesky],
    [增益/目标], [一阶滤波、slerp],
    [力], [导纳 x_ref + F/3000],
  ),
)

#v(3mm)

#text(size: 8.5pt, fill: muted)[源：`serl_franka_controllers` 的完整阻抗律；差异：伪逆用 Cholesky，重力/科氏用自带 RNEA；对象与力传感器是替身。]

// ================================================================
// 二、运行结果
// ================================================================
= 二、运行结果

#grid(
  columns: (1fr, 1fr, 1fr),
  gutter: 5mm,
  kpi("862,258", "拍 / 周期", "mean", "core · rv32im · 50 MHz"),
  kpi("17.2×", "超预算", "预算 50,000 拍", "等效需要 862 MHz", color: accent, bg: accent-lt),
  kpi("58", "Hz", "50 MHz 下只能跑", "1 kHz 的 1/17.2", color: good, bg: good-lt),
)

#v(5mm)

#card(title: "1,099 个周期的分布（放大）")[
  #range-zoom(832508, 862258, 868529, 830000, 870000)
  #v(1mm)
  #text(size: 8.5pt, fill: muted)[横轴只画实测区间 830k–870k（min–max 4.2%）；1 ms 预算在区间外，见上方 KPI。]
]

// ================================================================
// 版本与增量
// ================================================================
= 版本与增量

#clean-table(
  columns: (2.6fr, 0.7fr, 1.1fr, 1.6fr),
  table.header([版本], [周期], [mean 拍数], [说明]),
  [位姿跟踪 IK], [16 ms], [931,156], [仅对照],
  [简化阻抗], [1 ms], [843,425], [无钳位 / 积分 / 滤波],
  [SERL 完整阻抗], [1 ms], [858,977], [无外力],
  [SERL + 力（未闭环）], [1 ms], [861,194], [力只做检测],
  [*SERL + 力闭环*], [1 ms], [*862,258*], [当前版本],
)

#v(3mm)

#card(title: "相对简化阻抗的增量")[
  #bar-row("完整控制律", "+15,552 拍", 0.864, note: "+1.84%")
  #bar-row("力接入（未闭环）", "+2,217 拍", 0.123, note: "+0.26%")
  #bar-row("闭合力环", "+1,064 拍", 0.059, color: good, note: "+0.13%")
]

// ================================================================
// 开销分布
// ================================================================
= 开销分布

#text(size: 10pt, fill: muted)[零空间 + RNEA + FK = 90.5%；单次三角 6,126 拍，全免也只省 5.1%。]

#v(3mm)

#stack-bar((
  (v: 320299, c: primary, label: "零空间"),
  (v: 273051, c: rgb("#3d7ea6"), label: "RNEA"),
  (v: 169377, c: rgb("#6fa3c4"), label: "FK"),
  (v: 38794, c: rgb("#9dc1d8"), label: "循环"),
  (v: 29719, c: accent, label: "阻抗律"),
  (v: 12185, c: rgb("#cbd5e1"), label: "雅可比"),
))

#v(4mm)

#grid(
  columns: (1fr, 1fr, 1fr, 1fr, 1fr, 1fr),
  gutter: 2mm,
  legend(primary, "零空间", "38.0%"),
  legend(rgb("#3d7ea6"), "RNEA", "32.4%"),
  legend(rgb("#6fa3c4"), "FK", "20.1%"),
  legend(rgb("#9dc1d8"), "循环", "4.6%"),
  legend(accent, "阻抗", "3.5%"),
  legend(rgb("#cbd5e1"), "雅可比", "1.4%"),
)

#v(4mm)

#bar-row("零空间投影", "320,299 拍", 1.0, note: "38.0%")
#bar-row("RNEA", "273,051 拍", 0.852, note: "32.4%")
#bar-row("FK", "169,377 拍", 0.529, note: "20.1%")
#bar-row("循环开销", "38,794 拍", 0.121, color: muted, note: "4.6%")
#bar-row("阻抗律 + 拼接", "29,719 拍", 0.093, color: muted, note: "3.5%")
#bar-row("雅可比", "12,185 拍", 0.038, color: muted, note: "1.4%")

// ================================================================
// 力闭环
// ================================================================
= 力闭环

#card(title: "闭合路径")[
  #grid(
    columns: (1fr, auto, 1.2fr, auto, 1.3fr, auto, 1fr),
    gutter: 2mm,
    align: horizon,
    [力 F],
    [→],
    [导纳 Δx = F/3000],
    [→],
    [伺服 q ← q + 0.2 J^+ e],
    [→],
    [新位姿],
  )
  #v(3mm)
  力从 `tcp_force` 进来，经一阶滤波后同时用于导纳、接触检测和力限。
]

#v(4mm)

#grid(
  columns: (1fr, 1fr, 1fr),
  gutter: 5mm,
  card(title: "接触检测")[力 > 2 N 时从 COMPLIANCE 切到 PRECISION。],
  card(title: "导纳修正")[Δx = F/3000，直接叠加到命令位姿。],
  card(title: "力限")[力 > 20 N 时停止下插。],
)

#v(4mm)

#grid(
  columns: (1fr, 1fr, 1fr, 1fr),
  gutter: 4mm,
  mini("0.95", "s", "进入接触"),
  mini("5.95", "N", "力峰值"),
  mini("1.98", "mm", "导纳推开命令"),
  mini("+3,281", "拍", "力相关增量（0.38%）"),
)

// ================================================================
// 核的执行
// ================================================================
= 核的执行

#grid(
  columns: (1fr, 1fr, 1fr),
  gutter: 5mm,
  kpi("6.67 亿", "条", "退休指令", "整段运行"),
  kpi("13.8 亿", "拍", "总周期", "含启动 IK 与打印"),
  kpi("0.4832", "IPC", "每拍退休指令", "上限 1.0", color: accent, bg: accent-lt),
)

#v(5mm)

#card(title: "整段运行")[
  #bar-row("每拍退休指令（IPC）", "0.4832", 0.4832, color: accent, note: "上限 1.0")
  #bar-row("分支预测准确率", "29.1%", 0.291, color: accent, note: "1.44 亿次分支")
  #v(1mm)
  #text(size: 9.5pt)[flush 9,302 万次；取指停顿 4,457 万拍。]
  #v(1mm)
  #text(size: 8.5pt, fill: muted)[统计覆盖整段运行，不是只统计 `controller.update()` 的计时窗口。]
]

// ================================================================
// 关节层
// ================================================================
= 关节层

#grid(
  columns: (1fr, 1.15fr),
  gutter: 6mm,
  card(title: "ODrive 电流环实测")[
    #bar-row("20 kHz 预算", "2,500 拍", 0.199, color: good, note: "50 µs")
    #bar-row("一次迭代", "12,561 拍", 1.0, color: accent, note: "差 5 倍")
    #text(size: 8.5pt, fill: muted)[50 MHz、软浮点；定点 / FPU 版还没量。]
  ],
)

#v(4mm)

#grid(
  columns: (1fr, 1fr, 1fr),
  gutter: 4mm,
  mini("3.98", "kHz", "单路（50 MHz）"),
  mini("663", "Hz", "单核顺序跑 6 路"),
  mini("5×", "", "离 20 kHz 的差距"),
)

#v(4mm)

#card(title: "6 合 1 的价值")[共享 PWM / ADC、跨轴同步、确定性的采样与执行。]

// ================================================================
// 传感链路
// ================================================================
= 传感链路：带宽

#clean-table(
  columns: (2.2fr, 1.7fr, 1.2fr, 1fr),
  table.header([数据], [通道与速率], [带宽], [跨链路]),
  [关节控制回路], [5 值 × 20 kHz], [400 KB/s / 关节], [否],
  [关节遥测], [6 路 × 3 值 × 1 kHz], [72 KB/s], [是],
  [三维力], [3 值 × 1 kHz], [12 KB/s], [是],
  [触觉 16×16×3], [768 通道 × 1 kHz], [1.5 MB/s], [是],
  [双目 640×480], [2 × 30 Hz], [55 MB/s], [直连主控],
)

#v(5mm)

#grid(
  columns: (1fr, 1fr, 1fr),
  gutter: 5mm,
  card(title: "三维力 12 KB/s")[
    3 个浮点 × 1 kHz。一根 1 Mbit/s 的串口有 10 倍余量，压不压都不影响链路。
  ],
  card(title: "触觉 1.5 MB/s")[
    768 通道 × 2 B × 1 kHz。跨链路里唯一有量的；能压多少取决于通道相关性，还没测。
  ],
  card(title: "双目 55 MB/s")[
    2 × 640×480×3 B × 30 Hz。直连主控，压缩属于视觉链路内部的事。
  ],
)

#v(4mm)

#bar-row("触觉占跨链路", "1.5 MB/s", 0.97, color: accent, note: "1.6 MB/s 的 97%")

// ================================================================
// 传感链路：延迟
// ================================================================
= 传感链路：延迟

#text(size: 9.5pt, fill: muted)[串行化时间；裸字节，不含协议、采样、执行。]

#v(3mm)

#clean-table(
  columns: (1.4fr, 1fr, 1fr, 1fr, 1fr, 1fr),
  table.header([数据], [每帧], [1 Mbit/s], [10 Mbit/s], [100 Mbit/s], [1 Gbit/s]),
  [三维力], [12 B], [96 µs], [9.6 µs], [0.96 µs], [0.1 µs],
  [关节遥测], [72 B], [576 µs], [57.6 µs], [5.8 µs], [0.58 µs],
  [触觉], [1,536 B], [12.3 ms], [1.23 ms], [123 µs], [12.3 µs],
  [双目（一帧）], [1.84 MB], [14.7 s], [1.47 s], [147 ms], [14.7 ms],
)

#v(2mm)

#text(size: 8.5pt, fill: muted)[关节遥测按 6 关节 × 3 值 × 4 B 算；Panda 的腕部多 1 个关节。]

#v(4mm)

#text(size: 10pt)[1 kHz 周期内（1 Mbit/s，力与关节状态同拍到达）]

#v(2mm)

#stack-bar((
  (v: 576, c: primary, label: "关节遥测"),
  (v: 96, c: accent, label: "三维力"),
  (v: 328, c: rgb("#cbd5e1"), label: "其余"),
), height: 8mm)

#v(2mm)

#grid(
  columns: (1fr, 1fr, 1fr),
  legend(primary, "关节遥测 576 µs", "57.6%"),
  legend(accent, "三维力 96 µs", "9.6%"),
  legend(rgb("#cbd5e1"), "其余 328 µs", "32.8%"),
)

#v(3mm)

#text(size: 9.5pt)[不含协议、打包、转发排队，也不含采样/转换和下行命令。1 Mbit/s 下串行化占 67.2%，10 Mbit/s 降到 6.7%；862 MHz 的控制器本身就要 1 ms，I/O 必须与计算重叠。]

// ================================================================
// 四、电机层仿真
// ================================================================
= 四、电机层仿真

#text(size: 10pt, fill: muted)[选中形态：6 颗独立 MCU + 1 个主控。]

#v(3mm)

#grid(
  columns: (1.2fr, auto, 1fr),
  gutter: 5mm,
  align: horizon,
  card(title: "6 个关节节点", fill: primary-lt, stroke-c: primary.lighten(50%))[
    - 每个节点一颗 MCU；
    - 私有 CLINT、定时器、PWM / ADC；
    - 本地 I2C / UART / CAN；
    - 不共享内存。
  ],
  [→ #text(size: 8.5pt, fill: muted)[chiplink]],
  card(title: "1 个主控", fill: good-lt, stroke-c: good, title-c: good)[
    - 大模型 / 规划 / 视觉；
    - 通过消息访问关节节点；
    - 不直接读写节点内存。
  ],
)

#v(4mm)

#grid(
  columns: (1.2fr, 1fr),
  gutter: 6mm,
  card(title: "为什么选它", fill: good-lt, stroke-c: good, title-c: good)[
    - 与实验室"6 个电机端 + 1 个主控"的物理形态一致；
    - 每个节点私有 CLINT、定时器和设备，避开共享内存与缓存一致性；
    - remu 一个实例一个节点，先把时间语义跑对，再谈加速。
  ],
  card(title: "仿真落点")[
    - 单核 remu × 7 + 主机 plant；
    - 1 ms barrier；
    - chiplink 只走消息，不共享内存。
  ],
)

// ================================================================
// remu 多节点
// ================================================================
= remu 多节点

#grid(
  columns: (1fr, 1fr, 1fr, 1fr),
  gutter: 4mm,
  mini("7", "个提交", "6 个多节点 + 1 个格式化"),
  mini("41", "个文件", "+2,084 / −474 行"),
  mini("23", "个测试", "diff 中新增"),
  mini("256", "KiB", "每节点输出缓存"),
)

#v(4mm)

#grid(
  columns: (1.05fr, 1fr),
  gutter: 6mm,
  card(title: "已经能做什么")[
    - `--node [ELF]`：一次一个处理器，`--elf/--bin` 移除；
    - 每个节点独立线程，`stop` 广播到所有节点；
    - `continue` 只跑焦点，`continue all` 跑全部；`select N` 切焦点；
    - 焦点节点 UART 实时打印，其他节点缓存尾部，`select` 或 batch 退出时冲刷；
    - 退出码合并：任一节点 bad exit 即失败，good exit 优先于 halt；
    - `run-app` 一个 app 一个节点，`--batch` 就是 `continue all`。
  ],
  card(title: "还不能做什么")[
    - nzea 后端只允许 1 个节点：DPI 上下文是进程全局的；
    - 节点之间没有共享内存、消息通道、统一虚拟时钟；
    - `continue all` 只是多线程并发，不是确定性 co-sim，跨节点时序不能当时间基准；
    - 电机仿真要的协调器与 chiplink 仍然要自己做。
  ],
)

#v(3mm)

#text(size: 8.5pt, fill: muted)[证据：remu `006d6d6..54f77c5`（7 个提交，含 1 个格式化）；`git diff --shortstat` 41 files，2,084 insertions，474 deletions；新增测试按 diff 中的 `#[test]` 计。]
#text(size: 8.5pt, fill: muted)[nzea 侧：`fd8caaf7`（11-23）已有定时器中断与 difftest 侧带，作为每节点 CLINT 的基础；本周两次提交为报告工具链与周报整理。]

// ================================================================
// 时间与链路
// ================================================================
= 时间与链路

#text(size: 9.5pt, fill: muted)[设计稿：时间、设备和链路的语义，代码尚未落地。]

#v(3mm)

#grid(
  columns: (1fr, auto, 1.4fr, auto, 1fr),
  gutter: 2mm,
  align: horizon,
  step([协调器 \ 虚拟时间 + 路由]),
  arrow(),
  step([chiplink \ 延迟 / 带宽 / 顺序]),
  arrow(),
  step([节点 0..6 \ 核 + 设备]),
)

#v(4mm)

#clean-table(
  columns: (0.8fr, 3.4fr),
  table.header([层], [约定]),
  [时间], [全局虚拟时钟 T；每节点本地 CLINT，`mtime = T × ratio + offset`；`mtimecmp` 本地；1 ms barrier],
  [设备], [每节点私有 MMIO；CLINT、I2C、UART、CAN 都留在节点内；设备不共享],
  [通信], [跨节点只走消息；chiplink 只做传输层，不绑定 I2C；不共享内存],
)

#v(4mm)

#grid(
  columns: (1.1fr, 1fr),
  gutter: 6mm,
  card(title: "为什么 1 ms barrier")[
    关节电流环 20 kHz（50 µs），1 ms 内正好 20 个周期；关节节点在本地自己跑，不需要每个电流环都全局同步。同步次数降到 1/20。
  ],
  card(title: "已有基础")[
    - 11-23 完成 machine timer interrupt 与 difftest sideband（`fd8caaf7`），每节点可以有独立定时器；
    - CLINT 的 10 MHz 时基只验证通路，不是电机环的中断源；
    - PWM 中点触发 ADC 的中断链路还没接。
  ],
)
