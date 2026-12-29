#let ink = rgb("#102933")
#let paper = rgb("#f8f8f3")
#let slate = rgb("#506571")
#let rule = rgb("#ced9d7")
#let teal = rgb("#007966")
#let mint = rgb("#79f3cb")
#let orange = rgb("#c44118")
#let apricot = rgb("#ff9d68")
#let dim = rgb("#b2c9cb")
#let mist = rgb("#e5eee9")
#let panel = rgb("#183743")
#let sans = ("Inter", "Noto Sans CJK SC")
#let mono = ("DejaVu Sans Mono", "Noto Sans CJK SC")

#let evidence = "remu-2026-12-15/"
#let motion = csv(evidence + "r3-evidence/run1.csv", row-type: dictionary).slice(125)
#let coord(row, axis, kind) = 1000 * float(row.at(axis + "_" + kind + "_m"))

#set document(title: "2026-12-18 周报", author: "nzea")
#set page(width: 280mm, height: 157.5mm, margin: (x: 15mm, y: 10mm))
#set text(font: sans, size: 12.5pt, fill: ink, lang: "zh")
#set par(leading: 0.6em)
#show raw: set text(font: mono, size: 10pt)
#show link: set text(fill: teal)

#let label(body, color: slate, size: 10pt) = text(font: mono, size: size, fill: color, body)
#let hint(body) = text(size: 10.5pt, fill: slate, body)
#let heavy(body, color: ink, size: 15pt) = text(size: size, weight: "bold", fill: color, body)
#let badge(body, bg: mist, fg: teal) = box(fill: bg, radius: 1.5pt, inset: (x: 2.2mm, y: 0.8mm),
  text(font: mono, size: 9pt, weight: "bold", fill: fg, body))
#let at(x, y, it) = place(top + left, dx: x, dy: y, it)
#let dot(x, y, radius, fill, stroke: none) = at(x - radius, y - radius, circle(radius: radius, fill: fill, stroke: stroke))
#let trace(points, color, width: 1.6pt, dash: "solid") = at(0pt, 0pt, curve(
  stroke: (paint: color, thickness: width, join: "round", cap: "round", dash: dash),
  curve.move(points.first()), ..points.slice(1).map(p => curve.line(p))))

#let card(title, body, color: teal) = block(width: 100%, inset: (top: 2.8mm), stroke: (top: 1.3pt + color))[
  #heavy(title, color: color, size: 14pt)
  #v(1.8mm)
  #body
]
#let kpi(num, unit, desc, color: teal, size: 30pt) = block(width: 100%)[
  #text(fill: color, weight: "bold", size: size, tracking: -0.04em)[#num]#h(1.4mm)#text(size: 11.5pt, fill: color)[#unit]
  #v(0.5mm)
  #text(size: 11.5pt)[#desc]
]
#let clean-table(columns: auto, size: 11.5pt, pad-y: 2.4mm, ..args) = {
  set text(size: size)
  table(columns: columns, align: left + horizon, inset: (x: 2.2mm, y: pad-y),
    stroke: (x, y) => (bottom: if y == 0 { 1pt + ink } else { 0.5pt + rule }), ..args)
}
#let hbar(val, max-val, color: teal, height: 4.5mm, right-text: none, text-color: ink) = grid(
  columns: (1fr, auto), gutter: 2.5mm, align: horizon,
  block(width: 100%, height: height, fill: rgb("#e6ecea"), radius: 1pt)[
    #rect(width: calc.min(100%, val / max-val * 100%), height: height, fill: color, radius: 1pt)
  ],
  if right-text != none { text(font: mono, size: 10pt, weight: "bold", fill: text-color, right-text) } else { [] }
)

#let slide(title, section, source, dark: false, body) = page(fill: if dark { ink } else { paper })[
  #let fg = if dark { white } else { ink }
  #let sub = if dark { dim } else { slate }
  #let key = if dark { mint } else { teal }
  #set text(fill: fg)
  #grid(columns: (1fr, auto), align: horizon,
    heavy(title, size: 22pt, color: fg),
    [#label(section, color: sub) #h(3.5mm) #label([/], color: key) #h(3.5mm) #context label(("0" + str(counter(page).get().first())).slice(-2), color: key, size: 12pt)])
  #v(1fr)
  #body
  #v(1fr)
  #block(width: 100%, stroke: (top: 0.6pt + if dark { rgb("#46616c") } else { rule }), inset: (top: 2.2mm))[
    #text(size: 8.5pt, fill: sub)[#source]
  ]
]

#let bus(left, middle, right, reverse: false) = grid(columns: (1fr, 8mm, auto, 8mm, 1fr), align: center + horizon,
  heavy(left, size: 13.5pt), [→], block(fill: ink, radius: 1.5pt, inset: (x: 3mm, y: 2mm), label(middle, color: mint, size: 10.5pt)),
  if reverse { [←] } else { [→] }, heavy(right, size: 13.5pt))

#let arm() = block(width: 90mm, height: 121mm)[
  #let gridline = rgb("#23414b")
  #for i in range(10) { at(i * 10mm, 0pt, line(end: (0pt, 120mm), stroke: 0.35pt + gridline)) }
  #for i in range(13) { at(0pt, i * 10mm, line(length: 90mm, stroke: 0.35pt + gridline)) }
  #for (x,y) in ((0,0),(90,0),(0,120),(90,120),(40,60)) {
    at(x * 1mm - 1.4mm, y * 1mm, line(length: 2.8mm, stroke: 0.7pt + dim))
    at(x * 1mm, y * 1mm - 1.4mm, line(end: (0pt, 2.8mm), stroke: 0.7pt + dim))
  }
  #let segments = ((20mm,92mm), (20mm,78mm), (48mm,42mm), (33mm,20mm), (75mm,45mm), (75mm,61mm))
  #for i in range(segments.len() - 1) {
    let path = (segments.at(i), segments.at(i+1))
    let width = (16mm,13mm,11mm,10mm,8mm).at(i)
    trace(path, ink, width: width + 2mm)
    trace(path, if i == 2 { mint } else { paper }, width: width)
    trace(path, rgb("#537076"), width: 0.6pt, dash: "dashed")
  }
  #for (i, p) in segments.slice(1,5).enumerate() {
    let (x,y) = p
    let r = (9.5mm,8.5mm,7mm,6mm).at(i)
    dot(x, y, r, ink, stroke: 1.5pt + mint)
    dot(x, y, r * 0.65, ink, stroke: 0.6pt + dim)
    dot(x, y, r * 0.22, mint)
  }
  #at(7mm, 97mm, rect(width: 26mm, height: 5mm, fill: mint, radius: 0.8mm))
  #at(2mm, 103mm, line(length: 36mm, stroke: 0.8pt + dim))
  #at(68mm, 60mm, rect(width: 14mm, height: 5mm, fill: mint))
  #for x in (70mm,80mm) { trace(((x,65mm),(x,72mm)), paper, width: 1.8mm) }
  #trace(((75mm,72mm),(75mm,83mm)), mint, width: 0.8pt, dash: "dotted")
  #trace(motion.map(r => (75mm + coord(r,"y","ref") * 0.11mm, 83mm + (554 - coord(r,"x","ref")) * 0.11mm)), apricot)
  #for i in (75,183,268,344) {
    let r = motion.at(i)
    dot(75mm + coord(r,"y","ref") * 0.11mm, 83mm + (554 - coord(r,"x","ref")) * 0.11mm, 1.1mm, apricot)
  }
]

// ==================== 01 封面 ====================
#page(fill: ink, margin: (x: 15mm, y: 14mm))[
  #set text(fill: white)
  #place(right + horizon, dy: 1mm, arm())
  #block(width: 154mm)[
    #v(2mm)
    #heavy([2026-12-18 周报], size: 35pt, color: white)
    #v(1mm)
    #label([2026.12.07 – 12.18  ·  nzea & remu], color: mint, size: 12.5pt)
    #v(9mm)
    #heavy([本周要点], color: mint, size: 14pt)
    #v(5mm)
    #set text(size: 13.5pt)
    #grid(columns: (11mm, 1fr), row-gutter: 8mm,
      ..(
        [小核与 PPA · 1 GHz / 五档策略 / `area` 41.7k µm²],
        [浮点与确定性 · RV32IMF / ITCM 0–2 拍],
        [国产 MCU · 关节分工 · 相关工作调研],
      ).enumerate().map(((i, item)) => (label([0#(i+1)], color: mint, size: 11.5pt), item)).flatten())
  ]
]

// ==================== 02 1 GHz 预布局时序与硬件浮点 ====================
#slide([核心性能与硬件浮点], [nzea  /  c086132a → 6cbecd74],
  [来源：goal/core-baseline.md、build/profiles/riscv32imf/summary.json　·　55 nm icsprout55 H7CL (1.2 V, 25 °C) 布局前 STA；匹配控制核 step.cpp（1 拍理想存）])[
  #grid(columns: (1.18fr, 1fr), gutter: 9mm, align: horizon, [
    #clean-table(columns: (1.55fr, 0.85fr, 0.9fr, 0.9fr, 0.95fr), size: 10.6pt, pad-y: 2mm,
      [控制核版本（同控制样本）], [Fmax], [总面积], [全流程拍数], [最慢 FOC 步],
      [A0 · RV32IM (`ba5b4b69`)], [972 MHz], [60.6k µm²], [85,044], [12,359 拍],
      [重构达标 (`c086132a`)], [1,028 MHz], [66.0k µm²], [77,480], [11,188 拍],
      [短恢复+小BTB (`5e0f433c`)], [#heavy([1,021 MHz], color: teal, size: 10.8pt)], [65.3k µm²], [#heavy([65,772], color: teal, size: 10.8pt)], [9,453 拍],
      [两路 TAGE 早重启 (`v32`)], [1,026 MHz], [100.0k µm²], [55,267], [—],
      [*RV32IMF 硬浮点* (`baseline`)], [523.5 MHz], [96.1k µm²], [#heavy([12,697], color: orange, size: 10.8pt)], [#heavy([1,633 拍], color: orange, size: 10.8pt)],
    )
    #v(2mm)
    #hint[注：RV32IM 退休 42,925 条指令，RV32IMF 退休 1,461 条（含 1,080 条 FP 指令），56 个输出字与主机逐位一致；HardFloat 通过 62,336 组 SoftFloat 向量。]
  ], [
    #card([控制样本最慢单步 FOC（`step.cpp`）])[
      #label([A0 · RV32IM 软浮点], size: 9.5pt)
      #hbar(12359, 13000, color: slate, height: 3.6mm, right-text: "12,359 拍")
      #v(1.4mm)
      #label([现默认 · RV32IM（短恢复+年轻前递+小BTB）], size: 9.5pt)
      #hbar(9453, 13000, color: teal, height: 3.6mm, right-text: "9,453 拍")
      #v(1.4mm)
      #label([20 kHz 参考线 @ 50 MHz（50 MHz ÷ 20 kHz）], size: 9.5pt)
      #hbar(2500, 13000, color: dim, height: 3.6mm, right-text: "2,500 拍")
      #v(1.4mm)
      #label([RV32IMF 硬浮点（HardFloat，523.5 MHz）], color: orange, size: 9.5pt)
      #hbar(1633, 13000, color: orange, height: 3.6mm, right-text: "1,633 拍", text-color: orange)
    ]
    #v(2.5mm)
    #grid(columns: (1fr, 1.15fr), gutter: 5mm,
      kpi("−22.7", "%", [RV32IM 控制周期降幅], size: 22pt),
      kpi("32.66", "µs", [IMF FOC @ 50 MHz（520 MHz 仅 3.14 µs）], color: orange, size: 22pt))
  ])
]

// ==================== 04 五档 PPA 可配置微架构 ====================
#slide([五档 PPA 微架构策略], [nzea  /  88a337d4],
  [来源：doc/microarch-plan.md、build/profiles/riscv32im/summary.json、ipc/synth/　·　55 nm icsprout55 H7CL @ 1 GHz 目标；耗时 = 拍数 / Fmax])[
  #grid(columns: (1.52fr, 1fr), gutter: 9mm, align: horizon, [
    #clean-table(columns: (1.42fr, 0.9fr, 0.72fr, 0.84fr, 0.84fr, 0.82fr), size: 10.4pt, pad-y: 2.1mm,
      [RV32IM Profile], [总面积/µm²], [DFF], [Fmax/MHz], [控制拍数], [估算耗时],
      [`baseline`（原）], [66,179], [4,464], [1,004.3], [65,772], [65.5 µs],
      [*`baseline`（现）*], [#heavy([62,524], color: teal, size: 10.6pt)], [#heavy([3,919], color: teal, size: 10.6pt)], [983.2], [65,772], [#heavy([66.9 µs], color: teal, size: 10.6pt)],
      [*`area`* · 小核], [#heavy([41,699], color: teal, size: 10.6pt)], [#heavy([2,385], color: teal, size: 10.6pt)], [#heavy([1,037.6], color: teal, size: 10.6pt)], [101,772], [98.1 µs],
      [`ppa` · 均衡], [67,394], [4,567], [680.7], [62,042], [91.1 µs],
      [`freq` · 主频], [64,570], [4,362], [764.2], [65,638], [85.9 µs],
      [`ipc` · TAGE], [#heavy([128,447], color: orange, size: 10.6pt)], [#heavy([10,367], color: orange, size: 10.6pt)], [624.4], [53,468], [85.6 µs],
    )
    #v(2.5mm)
    #hint[另：RV32IMF `ppa` 较 `baseline` 提频 +3.3%（523.5 → 540.6 MHz）、缩周期 −3.2%（12,697 → 12,296 拍），面积 +6.9%。]
  ], [
    #card([两层正交配置（零破坏基线）])[
      #text(size: 11pt)[参考 RocketChip / 香山：RTL 只看正交机制枚举，`--profile` 展开预设并支持单项覆写与 `resolved-config.json` 落盘。]
      #v(1.2mm)
      #badge([RVC 16-bit]) #badge([Store Buffer]) #badge([WB DCache]) #badge([Sideband CSR]) #badge([操作数隔离]) #badge([CorePlan])
    ]
    #v(2mm)
    #card([相对原 Baseline 面积与 DFF], color: orange)[
      #label([`area`（−37.0% 面积 / −46.6% DFF）], color: teal, size: 9.3pt)
      #hbar(41699, 130000, color: teal, height: 3.4mm, right-text: "41.7k", text-color: teal)
      #v(1mm)
      #label([`baseline` 瘦身（−5.5% 面积 / −12.2% DFF）], size: 9.3pt)
      #hbar(62524, 130000, color: ink, height: 3.4mm, right-text: "62.5k")
      #v(1mm)
      #label([`ipc`（+94.1% 面积 / +132.2% DFF）], color: orange, size: 9.3pt)
      #hbar(128447, 130000, color: orange, height: 3.4mm, right-text: "128.4k", text-color: orange)
    ]
  ])
]

// ==================== 05 确定性存储与外设瓶颈 ====================
#let range-bar(lo, hi, max-v, color: teal, caption: "") = grid(
  columns: (42mm, 1fr, 20mm), gutter: 2mm, align: horizon,
  label(caption, size: 9.3pt, color: ink),
  block(width: 100%, height: 3.8mm, fill: rgb("#e6ecea"), radius: 1pt)[
    #at(lo / max-v * 100%, 0pt,
      rect(width: calc.max(2.5%, (hi - lo) / max-v * 100%), height: 3.8mm, fill: color, radius: 1pt))
  ],
  label(str(lo) + "–" + str(hi) + " 拍", size: 9.3pt, color: color)
)

#slide([确定性存储], [nzea  /  ITCM + DTCM 实测],
  [来源：goal/core-baseline.md §§A6–A7　·　RV32I Tile，ITCM 32 KiB + DTCM 16 KiB；左：tcm\_irq.S（8 次 CLINT 中断 + load 干扰）；右：just test-tcm（8 次热循环）])[
  #grid(columns: (1.12fr, 1fr), gutter: 10mm, align: horizon, [
    #card([01　CLINT 定时中断响应区间（关 vs 开 Cache）])[
      #range-bar(0, 18, 90, color: slate, caption: "RAM+Cache · Trap")
      #v(1.1mm)
      #range-bar(10, 42, 90, color: slate, caption: "RAM+Cache · 首条处理")
      #v(1.1mm)
      #range-bar(20, 75, 90, color: slate, caption: "RAM+Cache · MRET")
      #v(2.5mm)
      #range-bar(0, 29, 90, color: orange, caption: "RAM 无Cache · Trap")
      #v(1.1mm)
      #range-bar(23, 54, 90, color: orange, caption: "RAM 无Cache · 首条处理")
      #v(2.5mm)
      #range-bar(0, 2, 90, color: teal, caption: "ITCM/DTCM · Trap")
      #v(1.1mm)
      #range-bar(10, 13, 90, color: teal, caption: "ITCM/DTCM · 首条处理")
      #v(1.1mm)
      #range-bar(17, 20, 90, color: teal, caption: "ITCM/DTCM · MRET")
      #v(2.5mm)
      #hint[口径：MTIP 上升沿起算。关 Cache 放 ITCM/DTCM 后 48 次中断全返回，无 Cache Miss 抖动。]
    ]
  ], [
    #grid(columns: (1fr, 1fr), gutter: 6mm,
      kpi("0–2", "拍", [ITCM/DTCM Trap 进入（Cache 为 0–18 拍）], size: 28pt),
      kpi("3", "拍", [首条处理指令抖动（10–13 vs 10–42 拍）], size: 28pt))
    #v(5mm)
    #card([02　同循环访存耗时对照（`just test-tcm`）], color: ink)[
      #clean-table(columns: (1.45fr, 0.85fr, 1.05fr), size: 10.8pt, pad-y: 2.4mm,
        [存储配置], [首次调用], [热循环区间],
        [RAM + Cache], [283 拍], [55–75 拍],
        [RAM 无 Cache], [231 拍], [220–231 拍],
        [*ITCM/DTCM 无 Cache*], [#heavy([62 拍], color: teal, size: 11pt)], [#heavy([48–62 拍], color: teal, size: 11pt)],
      )
      #v(2.5mm)
      #hint[TCM 为片上直连 SRAM，上电搬运一次后固定延迟访问，兼具确定性与低延迟。]
    ]
  ])
]

// ==================== 05 关节 MCU 横向对比 ====================
#let servo = "https://github.com/hpmicro/hpm_apps/blob/main/apps/robot_server3.0/README_zh.md"
#let drive = "https://www.hpmicro.com/industry-applications/industrial/41"
#let master = "https://github.com/hpmicro/hpm_apps/blob/main/apps/ecat_master_motor_control/README_zh.md"
#let rose = "https://people.eecs.berkeley.edu/~ysshao/assets/papers/RoSE_ISCA_2023.pdf"
#let renode = "https://github.com/renode/renode/blob/master/scripts/single-node/verilated_ibex.resc"

#slide([关节 MCU 横向对比], [国产替代  /  对标原选型 TI F28P650],
  [来源：#link("https://www.ti.com/product/TMS320F28P650DK")[TI F28P650 手册] · #link(drive)[HPM6E80] · #link(servo)[HPM6E6Y 关节] · #link("https://www.hpmicro.com/product-center/microcontroller/hpm6p00")[HPM6P81] · #link("https://www.fortiortech.com/applications/smart-robots/robot-joint")[峰岹 FU6332]（均为厂商标称规格）])[
  #clean-table(columns: (0.95fr, 1.5fr, 1.55fr, 1.4fr), size: 10.2pt, pad-y: 2mm,
    [功能维度], [*TI F28P650*（原选型）], [#heavy([先楫 HPM6E80], color: teal, size: 10.4pt)（带 ESC）], [*先楫 HPM6P81*（无 ESC）],
    [*核架构 / 主频*], [2×200 MHz C28x + CLA 协核], [2×600 MHz RISC-V (IMAFDCBP)], [2×600 MHz RISC-V (IMAFDCP)],
    [*浮点 / 控算*], [FPU64 + TMU 三角加速 + CLA], [双精度 FPU + 硬件电流环 (VSC/CLC)], [双精度 FPU + 硬件电流环 + PLA],
    [*PWM 精度*], [36 路 ePWM / HRPWM（150 ps）], [32 路增强 PWM（*100 ps*）], [32 路高分辨 PWM],
    [*模拟 / 采样*], [3×16-bit ADC (1.19 MSPS) + 11 比较器], [4×16-bit ADC (2 MSPS) + 2×4 路 SDM], [4×16-bit ADC + 8 比较器 + DAC],
    [*编码器反馈*], [eQEP / 外部编码器接口], [增量 + 绝对值 (SEI) + 旋变 + 磁编], [增量 + 绝对值 (SEI) + QEO],
    [*工业总线*], [集成 EtherCAT ESC + 2×CAN-FD + *FSI*], [集成 EtherCAT ESC + TSN + 8×CAN-FD], [多路 CAN-FD（*无内置 ESC*）],
    [*落地实证*], [原机关节板（后缀与固件特性待核）], [100–750 W 伺服 (CSP/CSV/CST)；同系 HPM6E6Y 已通 TwinCAT], [面向 CAN-FD 或外置 ESC 关节],
  )
  #v(3mm)
  #block(fill: mist, inset: 3mm, width: 100%)[
    #text(size: 10.6pt)[*横向判读*：先楫 HPM6E 在主频（3×）、PWM 分辨率（100 vs 150 ps）与 ADC 吞吐上已对标甚至超出 F28P650；主要迁移风险不在硬件纸面指标，而在 *C28x/CLA/TMU 固件重写*与 *TI 专有 FSI 链路无直接对等外设*（另：峰岹 FU6332 暂未确认 CiA402 兼容）。]
  ]
]

// ==================== 06 总控 MCU 横向对比 ====================
#slide([总控 MCU 横向对比], [国产替代  /  对标原选型 TI AM2434],
  [来源：#link("https://www.ti.com/product/AM2434")[TI AM2434 手册] · #link("https://www.hpmicro.com/industry-applications/industrial/27")[HPM6750 PLC] · #link(master)[HPM6800 主站] · #link("https://github.com/hpmicro/hpm_apps/blob/main/apps/ethercat_master/README_zh.md")[CherryECAT] · #link("https://www.gd32mcu.com/cn/detail/535")[GD32H759]])[
  #clean-table(columns: (0.9fr, 1.45fr, 1.38fr, 1.32fr, 1.25fr), size: 10pt, pad-y: 2mm,
    [功能维度], [*TI AM2434*（原选型）], [#heavy([先楫 HPM6750], color: teal, size: 10.2pt)], [*先楫 HPM6800*], [*兆易 GD32H759*],
    [*核与主频*], [4×800 MHz R5F + 400 MHz M4F 安全核], [2×816 MHz RISC-V（双发射）], [1×600 MHz RISC-V], [1×600 MHz Cortex-M7],
    [*TCM / SRAM*], [64–128 KB TCM/簇 + 2 MB SRAM (ECC)], [256 KB ILM+DLM/核 + 最高 2 MB SRAM], [256 KB ILM+DLM + 1 MB SRAM], [512 KB ITCM/DTCM + 1 MB SRAM],
    [*外扩 / 加速*], [16-bit DDR4/LPDDR4 (ECC)], [16/32-bit SDRAM + 双 XPI], [DDR2/DDR3/DDR3L + 2.5D GPU], [3.8 MB 片上 Flash + TMU/FAC],
    [*工业总线*], [*2×PRU-ICSSG*（可编程实时网）+ FSI], [2×千兆网 (IEEE 1588) + 4×CAN-FD], [1×千兆网 + 8×CAN-FD], [1×以太网 MAC + 3×CAN-FD],
    [*主站实证*], [TI 工业栈 / PRU 硬件定时], [官方双 GbE EtherCAT PLC 主站], [CherryECAT（默认 1 ms，标称 < 40 µs / 抖动 < 3 µs）], [仅脉冲插补 (+FPGA)，非工业总线],
    [*核心差异*], [多核隔离 + 安全核 + PRU 引擎], [核数减半，*无 PRU 硬件状态机*], [单核算力偏弱，偏向 HMI 演示], [*无 PRU/ESC*，不等同替代],
  )
  #v(3mm)
  #block(fill: mist, inset: 3mm, width: 100%)[
    #text(size: 10.6pt)[*横向判读*：AM2434 的核心壁垒不是单核主频，而是 *4×R5F 多核 + M4F 功能安全核 + 双 PRU-ICSSG 硬件实时总线*。若原机仅跑标准软件 EtherCAT 主站，优先评估 *HPM6750 / HPM6800*；若深度依赖 PRU 定制帧、FSI 或 ECC 安全隔离，替换门槛显著抬升。]
  ]
]

// ==================== 14 关节为什么需要 CPU ====================
#slide([关节软硬件分工], [架构取舍  /  关节要不要 CPU],
  [资料：#link("https://www.analog.com/en/products/tmc4671.html")[ADI TMC4671] · #link("https://github.com/hpmicro/hpm_sdk/blob/main/samples/motor_ctrl/bldc_foc/README_zh.rst")[先楫 FOC] · #link("https://www.ti.com/tool/TIDA-010948")[TI TIDA-010948] · foc-2026-11-23 · goal/core-baseline.md])[
  #grid(columns: (1fr, 1fr, 1fr), gutter: 7mm,
    card([纯硬件伺服 · TMC4671], color: slate)[
      电流/速度/位置环全硬连线，无需 CPU 逐拍介入，确定性极高；但改动控制律受硬件定型限制。
    ],
    card([小核 + 外设 · HPM6E / nzea 路线], color: teal)[
      固定环路下放定时外设，参数辨识、非线性补偿、总线与故障处理留给小核软件（20 kHz 电流环 + 1/5、1/20 外环分频）。
    ],
    card([多轴集中算 · AM243x], color: slate)[
      TI 参考设计单颗 R5F 在 62.5 µs 跑 6 轴 FOC；落地需把高速总线与多轴采样偏斜一起算清。
    ])
  #v(4.5mm)
  #grid(columns: (1.08fr, 1fr), gutter: 9mm, align: horizon, [
    #card([自研演进：从 80.1% 缺口到跨过门槛], color: orange)[
      - *上期 ODrive 软浮点*（`foc-2026-11-23`，含循环校验）：均值 *12,561 拍*，按 50 MHz / 20 kHz（2,500 拍）需砍 *80.1%*。
      - *本期 RV32IMF 控制样本*（`step.cpp`）：最慢单步 FOC 已压至 *1,633 拍*；叠加 `area` 核 41.7k µm² 与 ITCM 0–2 拍中断，说明“小核 + 精简算力/定点”具备可行性。
    ]
  ], [
    #card([定时触发锁存假设与退出条件])[
      #block(width: 100%, height: 31mm)[
        #for (x,t) in ((24mm,[采样]),(75mm,[锁存]),(110mm,[下拍锁存])) {
          at(x - 7mm,0mm,label(t, size: 9pt))
          at(x,5.5mm,line(end:(0mm,24mm),stroke:0.55pt + slate))
        }
        #for (y,t,ready,latch,c) in ((12mm,[有争用],86mm,110mm,orange),(24mm,[定时隔离],62mm,75mm,teal)) {
          at(0mm,y - 2mm,heavy(t,size: 10.5pt,color:c))
          trace(((24mm,y),(ready,y)),c,width:3.2pt)
          trace(((ready,y),(latch,y)),c,width:1.2pt,dash:"dashed")
          dot(ready,y,1.4mm,c)
          dot(latch,y,1.7mm,ink)
        }
      ]
      #hint[*退出条件*：先做定点基线与分段计时；若优化软件已达标，专用通路又省不下可观面积、能耗或裕量，就不硬做。]
    ]
  ])
]

// ==================== 15 相关工作与差异化定位 ====================
#slide([相关工作], [RTL + PPA + 延迟 + 具身仿真对标],
  [资料：#link("https://github.com/firesim/firesim")[FireSim] · #link(renode)[Renode] · #link("https://research.simbricks.io/documents/22sigcomm_simbricks.pdf")[SimBricks] · #link(rose)[RoSÉ (ISCA 23)] · #link("https://arxiv.org/html/2410.12142v4")[TinyMPC] · #link("https://arxiv.org/html/2505.16682v1")[MEbots]])[
  #clean-table(columns: (1.05fr, 1.35fr, 1.3fr, 1.35fr, 1.25fr), size: 10.3pt, pad-y: 2.1mm,
    [平台 / 工作], [处理器模型], [时间与多节点], [物理闭环], [PPA 口径 / 缺口],
    [*FireSim*], [Rocket/BOOM RTL], [显式链路/交换延迟], [无内置（需外接）], [偏大核集群，非 MCU 关节],
    [*Renode*], [支持 Verilator Ibex], [多机虚拟时间调度], [需外接], [优先验证复用其多节点调度],
    [*SimBricks*], [gem5/QEMU + RTL 网卡], [最小延迟点对点同步], [无], [不适用零延迟共享邮箱],
    [*RoSÉ* (ISCA 23)], [Rocket/BOOM+Gemmini], [FireSim ↔ AirSim 同步], [无人机视觉闭环], [Fig.16：同步间隔 10M→400M 拍即带偏轨迹],
    [*Accel-TinyMPC*], [RTL 加速器], [单控], [PyBullet 闭环], [ASAP7 估面积，功耗取自流片 Cygnus（跨平台）],
    [*MEbots*], [GVSoC (ISS，非 RTL)], [事件/周期模型], [Webots + 电机/电池], [整机能量账法可借鉴，但非综合 RTL],
    [#heavy([nzea + remu], color: teal, size: 10.6pt)], [5 档可配 RTL + RV32IMF], [双节点通信已通；待对表多 RTL], [MuJoCo 六轴 Lois], [已有同源 55 nm 面积/STA，下一步补功耗与闭环],
  )
  #v(3mm)
  #grid(columns: (1fr, 1fr), gutter: 10mm,
    block(fill: mist, inset: 3mm, width: 100%)[
      *RoSÉ 启示*：同步间隔放宽（10M → 400M 拍，请求到输出 130 → 400 ms）本身就能让轨迹发散，计时须拆开 CPU、链路与同步等待三笔账。
    ],
    block(fill: mist, inset: 3mm, width: 100%)[
      *核心评价标准*：在满足控制跟踪与截止期限约束下，比较*同一份综合 RTL* 的面积、主频与单周期能耗，不跨平台拼数。
    ])
]
