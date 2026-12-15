#let ink = rgb("#102933")
#let paper = rgb("#f8f8f3")
#let slate = rgb("#506571")
#let rule = rgb("#ced9d7")
#let teal = rgb("#007966")
#let mint = rgb("#79f3cb")
#let orange = rgb("#c44118")
#let apricot = rgb("#ff9d68")
#let dim = rgb("#b2c9cb")
#let sans = ("Inter", "Noto Sans CJK SC")
#let mono = ("DejaVu Sans Mono", "Noto Sans CJK SC")
#let evidence = "remu-2026-12-15/"
#let samples(file) = csv(evidence + file, row-type: dictionary).slice(125)
#let motion = samples("r3-evidence/run1.csv")
#let delayed = samples("r4-evidence/delay.csv")
#let coord(row, axis, kind) = 1000 * float(row.at(axis + "_" + kind + "_m"))
#let error(row) = calc.sqrt(("x", "y", "z").map(a =>
  calc.pow(coord(row, a, "ref") - coord(row, a, "meas_before"), 2)).sum())
#let base-error = motion.map(error)
#let delay-error = delayed.map(error)

#set document(title: "2026-12-18 周报", author: "nzea")
#set page(width: 280mm, height: 157.5mm, margin: (x: 15mm, y: 10mm))
#set text(font: sans, size: 13pt, fill: ink, lang: "zh")
#set par(leading: 0.63em)
#show raw: set text(font: mono, size: 10.5pt)
#show link: set text(fill: teal)

#let label(body, color: slate, size: 10pt) = text(font: mono, size: size, fill: color, body)
#let hint(body) = text(size: 11pt, fill: slate, body)
#let heavy(body, color: ink, size: 16pt) = text(size: size, weight: "bold", fill: color, body)
#let at(x, y, it) = place(top + left, dx: x, dy: y, it)
#let dot(x, y, radius, fill, stroke: none) = at(x - radius, y - radius, circle(radius: radius, fill: fill, stroke: stroke))
#let trace(points, color, width: 1.6pt, dash: "solid") = at(0pt, 0pt, curve(
  stroke: (paint: color, thickness: width, join: "round", cap: "round", dash: dash),
  curve.move(points.first()), ..points.slice(1).map(p => curve.line(p))))
#let card(title, body, color: teal) = block(width: 100%, inset: (top: 3mm), stroke: (top: 1.2pt + color))[
  #heavy(title, color: color, size: 15pt)
  #v(2mm)
  #body
]
#let kpi(num, unit, desc, color: teal, size: 32pt) = block(width: 100%)[
  #text(fill: color, weight: "bold", size: size, tracking: -0.04em)[#num]#h(1.4mm)#text(size: 12pt, fill: color)[#unit]
  #v(0.7mm)
  #text(size: 12pt)[#desc]
]
#let clean-table(columns: auto, ..args) = {
  set text(size: 12pt)
  table(columns: columns, align: left + horizon, inset: (x: 2.4mm, y: 3mm),
    stroke: (x, y) => (bottom: if y == 0 { 1pt + ink } else { 0.5pt + rule }), ..args)
}
#let slide(title, section, source, take, dark: false, body) = page(fill: if dark { ink } else { paper })[
  #let fg = if dark { white } else { ink }
  #let sub = if dark { dim } else { slate }
  #let key = if dark { mint } else { teal }
  #set text(fill: fg)
  #grid(columns: (1fr, auto), align: horizon,
    heavy(title, size: 23pt, color: fg),
    [#label(section, color: sub) #h(4mm) #label([/], color: key) #h(4mm) #context label(("0" + str(counter(page).get().first())).slice(-2), color: key, size: 12pt)])
  #v(1fr)
  #body
  #v(1fr)
  #block(width: 100%, stroke: (top: 0.6pt + if dark { rgb("#46616c") } else { rule }), inset: (top: 3mm))[
    #grid(columns: (8mm, 1fr), align: horizon, heavy([→], color: key, size: 16pt), heavy(take, color: fg, size: 13pt))
    #v(1.5mm)
    #text(size: 8.5pt, fill: sub)[#source]
  ]
]

#let arm() = block(width: 92mm, height: 121mm)[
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

#page(fill: ink, margin: (x: 15mm, y: 15mm))[
  #set text(fill: white)
  #place(right + horizon, dy: 1mm, arm())
  #block(width: 150mm)[
    #v(3mm)
    #heavy([2026-12-18 周报], size: 36pt, color: white)
    #v(1mm)
    #label([2026.12.07 – 12.18  ·  nzea], color: mint, size: 13pt)
    #v(10mm)
    #heavy([本周要点], color: mint, size: 14pt)
    #v(4mm)
    #set text(size: 12.5pt)
    #grid(columns: (11mm, 1fr), row-gutter: 8mm,
      ..(
        [remu 跑通双节点通信，Mailbox 中断与共享 I²C 读写均通过。],
        [Panda 无窗口回放：IK 残差 RMS 0.117 mm，实测跟踪误差 RMS 13.687 mm。],
        [位置环（未接力反馈）指令晚一拍（+16 ms），跟踪 RMS 上升 12.23%。],
        [复算上期数据：IK 峰值高出均值 18.38%，按周期期限评估不能只看均值。],
        [调研国产关节/主站方案与相关仿真工作，待向机械臂组核对链路与模式。],
      ).enumerate().map(((i, item)) => (label([0#(i+1)], color: mint, size: 11pt), item)).flatten())
  ]
]

#let bus(left, middle, right, reverse: false) = grid(columns: (1fr, 10mm, auto, 10mm, 1fr), align: center + horizon,
  heavy(left), [→], block(fill: ink, inset: (x: 3mm, y: 2.5mm), label(middle, color: mint, size: 11pt)),
  if reverse { [←] } else { [→] }, heavy(right))

#slide([跨节点通信], [R1  /  remu 内置后端],
  [R1　report.md、mailbox.log、i2c.log　·　remu c59efb4　·　内置 ISA 后端，各跑一次（尚未接多 RTL）],
  [两条通路收发内容与顺序均正确；但串口带缓冲，日志打印先后不能当作总线时序。])[
  #heavy([上期做到多节点并发，这两周补上节点间数据通路。], size: 19pt)
  #v(6mm)
  #grid(columns: (1fr,1fr), gutter: 12mm,
    card([01　Mailbox 中断接收])[
      #v(3mm)
      #bus([RV32I], [FIFO], [RV32IM])
      #v(4mm)
      发送端依次写入 3 个字，最后写 0 结束。接收端在中断里读到 0 即退出，本身不校验内容，已另行核对接收日志。
      #v(4mm)
      #label([0xc0de0001　0xc0de0002　0xc0de0003], color: ink, size: 11pt)
      #v(2mm)
      #heavy([收发均 PASS　/　3 字顺序一致], color: teal, size: 12pt)
    ],
    card([02　I²C 共享寄存器])[
      #v(3mm)
      #bus([RV32I], [0x48], [RV32I], reverse: true)
      #v(4mm)
      两节点同为主设备，通过 0x48 共享寄存器中转。发送端写 4 字节与完成标志，接收端轮询读出并逐字节校验。
      #v(4mm)
      #label([0xde　0xad　0xbe　0xef], color: ink, size: 11pt)
      #v(2mm)
      #heavy([收发均 PASS　/　4 字节一致], color: teal, size: 12pt)
    ])
]

#let xy-plot() = block(width: 150mm, height: 94mm)[
  #let xy(r, kind) = (70mm + coord(r,"y",kind) * 0.50mm, (580 - coord(r,"x",kind)) * 0.50mm)
  #for i in range(8) { at(i * 20mm, 3mm, line(end: (0mm,80mm), stroke: 0.45pt + rule)) }
  #for i in range(5) { at(0mm, 3mm + i * 20mm, line(length: 140mm, stroke: 0.45pt + rule)) }
  #trace(motion.map(r => xy(r, "ref")), teal, width: 2.1pt)
  #trace(motion.map(r => xy(r, "meas_before")), orange, width: 1.4pt, dash: "dashed")
  #for (tick, name, dx, dy) in ((200,"P1",-7,4),(308,"P2",-3,3),(393,"P3",-3,-8),(469,"P4",-4,-9)) {
    let (x,y) = xy(motion.at(tick - 125), "ref")
    dot(x,y,1.8mm,paper,stroke: 1.5pt + teal)
    at(x + dx * 1mm, y + dy * 1mm, label(name, color: ink, size: 11pt))
  }
  #at(0mm,87mm,label([X ↑　Y →]))
  #at(103mm,89mm,line(length: 25mm,stroke: 1.2pt + ink))
  #at(130mm,87mm,label([50 mm]))
]

#slide([轨迹回放], [R2  /  Host + MuJoCo],
  [R2　report.md、run1.log、run2.log　·　图为 R3 / run1.csv 世界坐标等比投影，依次经过 P1–P4],
  [同一份路径点在两个独立进程下输出逐行一致，后续延迟实验可直接复用这条基准轨迹。])[
  #grid(columns: (150mm,1fr), gutter: 10mm, align: horizon, xy-plot(), [
    #label([XY 平面投影　/　Panda 七轴])
    #v(1mm)
    #heavy([━ 参考轨迹], color: teal, size: 12pt)　#heavy([┄ 仿真实测], color: orange, size: 12pt)
    #v(4mm)
    #kpi("683", "mm", [4 个路径点的参考路径总长（取整）])
    #v(4mm)
    录制路径点后脱离交互窗口无头回放，沿用原有位置伺服与扫描避障，不放额外障碍物。
    #v(3mm)
    #hint[前 2.0 s 归位稳定，随后 5.6 s 进入运动；每 16 ms 周期推进 8 个 2 ms 物理步。]
  ])
]

#slide([测量口径], [R3  /  第 250 周期示例],
  [R3　run1.csv、report.md　·　世界坐标系，仅计 7 个旋转关节（不含夹爪）；欧氏距离按未舍入坐标计算],
  [参考点、逆解指令、仿真实测统一走同一套正运动学，把“算得准”和“跟得上”拆开看。])[
  #grid(columns: (77mm,1fr), gutter: 10mm, align: horizon, [
    #kpi("4.000", "s", [本周期先读实际关节角，再下发新指令。], color: ink, size: 35pt)
    #v(4mm)
    #hint[指令下发后仿真推进到 4.016 s；推进后的读数归属下一拍，不与本周期参考点混配。]
  ], [
    #clean-table(columns: (1.4fr,1fr,1fr,1fr),
      [末端坐标 / mm], [X], [Y], [Z],
      [参考位置], [468.29], [−47.51], [604.37],
      [#heavy([IK 指令], color: teal, size: 12pt)], [468.45], [−47.59], [604.34],
      [#heavy([仿真实测], color: orange, size: 12pt)], [473.72], [−57.33], [591.68])
    #v(3mm)
    #grid(columns: (1fr,1fr), gutter: 6mm,
      kpi("0.183", "mm", [IK 残差（参考 vs 指令）], size: 25pt),
      kpi("16.931", "mm", [跟踪误差（参考 vs 实测）], size: 25pt, color: orange))
  ])
]

#let tx(i, w) = i / 350 * w
#let axes() = block(width: 165mm, height: 90mm)[
  #at(0mm,0mm,heavy([━ 参考],color: teal,size: 11pt))
  #at(33mm,0mm,heavy([○ IK 指令],size: 11pt))
  #at(72mm,0mm,heavy([━ 仿真实测],color: orange,size: 11pt))
  #at(137mm,0mm,label([单位 mm]))
  #for (i, axis) in ("x","y","z").enumerate() {
    let y = 10mm + 25mm * i
    let lo = (420, -140, 540).at(i)
    let hi = (570, 160, 690).at(i)
    let pts(kind) = motion.enumerate().map(((j,r)) => (18mm + tx(j,143mm), y + 19mm * (hi - coord(r,axis,kind)) / (hi - lo)))
    for (v,n) in ((0,hi),(19,lo)) {
      at(0pt,y + v * 1mm - 2mm,label(str(n), size: 9pt))
      at(18mm,y + v * 1mm,line(length: 143mm, stroke: 0.5pt + rule))
    }
    at(1mm,y + 7mm,heavy(upper(axis), size: 12pt))
    trace(pts("ref"),teal,width: 1.2pt)
    trace(pts("meas_before"),orange,width: 1.6pt)
    for (x,py) in pts("cmd").chunks(12).map(c => c.first()) {
      dot(x,py,0.67mm,paper,stroke: 0.75pt + ink)
    }
  }
  #for i in range(6) { at(17mm + tx(i * 1000 / 16,143mm),82mm,label(str(2+i))) }
  #at(151mm,82mm,label([7.6 s]))
]

#slide([末端跟踪], [R3  /  Host + MuJoCo],
  [R3　run1.csv、run2.csv 逐字节一致　·　统计单轮 350 个运动采样，误差取三维 RMS；指令每 12 点标一圆圈],
  [350 次 IK 求解全部收敛，但机械臂实际跟踪误差仍达厘米级，不能拿求解残差代替跟踪精度。])[
  #grid(columns: (165mm,1fr), gutter: 9mm, align: horizon, axes(), [
    #kpi("0.117", "mm", [IK 残差 RMS], size: 31pt)
    #v(1mm)
    #hint[峰值 0.199 mm]
    #v(5mm)
    #kpi("13.687", "mm", [跟踪误差 RMS], color: orange, size: 31pt)
    #v(1mm)
    #hint[峰值 21.562 mm]
    #v(4mm)
    #hint[IK 指令几乎贴着参考线走；轨迹换向时，实测末端明显滞后。]
  ])
]

#let bar-row() = block(width: 152mm, height: 85mm)[
  #at(0pt,0pt,label([三维跟踪误差 / mm]))
  #at(0mm,71mm,line(length: 148mm,stroke: 0.7pt + slate))
  #for (i,v) in base-error.slice(-6).enumerate() {
    let x = 4mm + 24.5mm * i
    let height = v * 2.5mm
    let c = if i == 0 { orange } else { teal }
    at(x,71mm - height,rect(width: 17mm,height: height,fill: c))
    at(x,64mm - height,heavy(str(calc.round(v,digits: 3)),size: 11pt,color: c))
    at(x,74mm,label("7." + str(504 + 16*i),size: 10pt))
  }
  #at(125mm,81mm,label([时间 / s]))
]
#slide([末点响应], [R3  /  第 469–474 周期],
  [R3　run1.csv 末 6 个采样点　·　8 mm 到点吸附阈值见 R2 / report.md；步长为相邻参考点三维距离],
  [误差峰值刚好落在末点吸附那一拍；单看这个峰值，还分不清插值跳变、伺服滞后和计算延迟各占多少。])[
  #grid(columns: (152mm,1fr), gutter: 12mm, align: horizon, bar-row(), [
    #heavy([7.504 s], color: orange, size: 23pt)
    #v(2mm)
    参考点进入末点 8 mm 范围内会直接吸附到位，这一拍跳了 7.66 mm，而平时每拍只走 1.92 mm。
    #v(5mm)
    #card([随后 80 ms（5 个周期）])[
      参考点和 7 个目标角保持不变，关节继续向目标收敛，误差从 21.562 mm 降到 11.976 mm。
    ]
  ])
]

#let packet(id, active: false) = block(width: 100%, fill: if active { teal } else { rgb("#e3eae7") },
  inset: 3mm, align(center,heavy(str(id), color: if active { white } else { slate }, size: 15pt)))
#slide([延迟注入], [R4  /  第 125 号指令],
  [R4　zero.csv、delay.csv　·　按指令编号跨行核对发出与生效时刻；两组各 475 周期，STATE_CTRL 逐拍回读 7 关节与夹爪],
  [125 号指令 2.000 s 发出，延迟组拖到 2.016 s 才写入执行器（仅指输入更新，不代表关节到位）。])[
  #grid(columns: (1fr,74mm),gutter: 10mm,align: horizon,[
    #grid(columns: (42mm,1fr,1fr,1fr),gutter: 2mm, row-gutter: 3mm,align: (left + horizon,center + horizon,center + horizon,center + horizon),
      label([区间起点]), label([1.984 s]),label([2.000 s]),label([2.016 s]),
      [发出编号],packet(124),packet(125,active:true),packet(126),
      [基线生效],packet(124),packet(125,active:true),packet(126),
      [延迟组生效],packet(123),packet(124),packet(125,active:true),
      hint([延迟组 J4 / rad]),label([−1.57079]),label([−1.57079]),label([−1.57370],color:teal))
    #v(4mm)
    #hint[首周期用初始姿态保持，末尾不补额外物理步。]
  ],[
    #kpi("+16", "ms", [只把指令生效时刻推迟一拍])
    #v(4mm)
    原样回放 R3 录下的关节与夹爪指令，不重算 IK；两组初态、参考时钟和物理步长完全一致。
  ])
]

#let error-plot() = block(width: 170mm,height: 87mm)[
  #at(0mm,0mm,label([三维误差 / mm], color: dim))
  #at(62mm,0mm,heavy([━ 基线],color: mint,size: 11pt))
  #at(99mm,0mm,heavy([┄ 延迟 16 ms],color: apricot,size: 11pt))
  #for level in range(0, 26, step: 5) {
    let y = 74mm - level * 2.48mm
    at(0pt,y - 2mm,label(str(level),color: dim))
    at(10mm,y,line(length: 154mm,stroke: 0.5pt + rgb("#36505a")))
  }
  #let pts(values) = values.enumerate().map(((i,v)) => (10mm + tx(i,154mm),74mm - 2.48mm * v))
  #trace(pts(base-error),mint,width: 1.8pt)
  #trace(pts(delay-error),apricot,width: 1.8pt,dash: "dashed")
  #for i in range(6) { at(9mm + tx(i * 1000 / 16,154mm),77mm,label(str(i+2),color: dim)) }
  #at(155mm,77mm,label([7.6 s], color: dim))
]
#slide([延迟对照], [R4  /  Host + MuJoCo],
  [R4　零延迟组逐点复现 R3　·　统计 2.000–7.600 s 共 350 点，曲线不做时间平移　·　增幅按未舍入值计算],
  [在这条轨迹上，指令晚一拍让跟踪 RMS 多出 1.674 mm；这里的 16 ms 是人为注入值，并非实测 CPU 延迟。], dark: true)[
  #grid(columns: (170mm,1fr), gutter: 8mm, align: horizon, error-plot(), [
    #kpi("+12.23", "%", [RMS　13.687 → 15.361 mm], color: apricot,size: 33pt)
    #v(5mm)
    #kpi("+8.52", "%", [峰值　21.562 → 23.399 mm], color: white,size: 25pt)
    #v(4mm)
    #text(fill: dim, size: 11.5pt)[注：上层按预录指令开环回放，底层位置伺服仍闭环，暂未接力反馈。]
  ])
]

#slide([耗时波动], [上期 RTL 数据复算],
  [2026-12-04　robot_ik-2026-11-25 / stat-\*.json　·　均值 = sum / steps，高出比例 = max / 均值 − 1；拍数取整],
  [按 16 ms 周期算，IK 均值对应 58.20 MHz，实测峰值对应 68.89 MHz（未计 I/O），评估实时性不能只看均值。])[
  #grid(columns: (64mm,1fr), align: horizon, gutter: 9mm, [
    #kpi("18.38", "%", [IK 实测峰值高出均值], color: orange,size: 35pt)
    #v(3mm)
    #text(size: 12pt)[50 MHz 下 16 ms 预算仅 800,000 拍，255 次 IK 采样全部超时。]
  ],[
    #clean-table(columns: (1.55fr,0.8fr,1fr,1fr,1.2fr),
      [负载], [采样数], [最小拍数], [均值拍数], [实测峰值],
      [*位姿跟踪 IK*], [255], [810,837], [931,156], [#heavy([1,102,310],color: orange,size:12pt)],
      [简化阻抗], [999], [838,669], [843,425], [847,138],
      [SERL], [1,199], [830,088], [858,977], [868,780],
      [SERL 力检测], [1,099], [830,439], [861,194], [868,377],
      [SERL 力闭环], [1,099], [832,508], [862,258], [868,529])
  ])
  #v(3mm)
  #hint[数据来自上期独立负载（与上页 Panda 回放无关）；实测峰值仅反映采样范围，不等于严格 WCET 上界。]
]

#let servo = "https://github.com/hpmicro/hpm_apps/blob/main/apps/robot_server3.0/README_zh.md"
#let drive = "https://www.hpmicro.com/industry-applications/industrial/41"
#let master = "https://github.com/hpmicro/hpm_apps/blob/main/apps/ecat_master_motor_control/README_zh.md"
#let rose = "https://people.eecs.berkeley.edu/~ysshao/assets/papers/RoSE_ISCA_2023.pdf"
#let renode = "https://github.com/renode/renode/blob/master/scripts/single-node/verilated_ibex.resc"

#slide([关节控制器], [国产替代  /  对标 TI F28P650],
  [原厂资料：#link("https://www.ti.com/product/TMS320F28P650DK")[TI DK 型号参考]　·　#link(servo)[先楫关节工程与原理图]　·　#link(drive)[工业伺服]　·　#link("https://www.hpmicro.com/industry-applications/industrial/38")[南天四轴驱动]　·　#link("https://www.fortiortech.com/applications/smart-robots/robot-joint")[峰岹关节方案]],
  [位置与速度控制已有成熟的国产关节方案；若实机下发转矩，需单独验证 CST 模式，不能照搬位置例程。])[
  #grid(columns: (1fr,1fr),gutter: 12mm,
    card([关节参考设计　/　先楫 HPM6E6Y])[
      #heavy([达妙 DM-J6006-2EC],size:19pt)

      24 V 输入、峰值 13 A，原理图与固件公开，已对接 TwinCAT 跑通 EtherCAT 从站。

      #heavy([支持 CSP 位置　·　CSV 速度],color:teal,size:14pt)
    ],
    card([工业伺服方案　/　先楫 HPM6E80])[
      #heavy([100–750 W 伺服驱动],size:19pt)

      配 17 位绝对值编码器，含位置、速度、力矩三环；同款芯片另有南天四轴驱动板。

      #heavy([额外支持 CST 转矩模式],color:orange,size:14pt)
    ])
  #v(6mm)
  #block(fill:rgb("#e5eee9"),inset:4mm,width:100%)[
    *移植要点*　实机 F28P650 后缀待核实；若原固件用到 C28x、CLA 或 TMU 特性，需重写算法并重测采样与 PWM 时序。峰岹 FU6332 另有国产关节硬件方案，但公开资料未确认 CiA402 协议兼容。]
]

#slide([总控制器], [国产替代  /  对标 TI AM2434],
  [原厂资料：#link("https://www.ti.com/product/AM2434")[AM2434]　·　#link(master)[HPM6800EVK 电机主站]　·　#link("https://github.com/hpmicro/hpm_apps/blob/main/apps/ethercat_master/README_zh.md")[CherryECAT 指标与例程]　·　#link("https://www.gd32mcu.com/cn/detail/535")[兆易创新 GD32H759 + FPGA]],
  [总控若只跑标准 EtherCAT 主站与运动下发，可先评估 HPM6800；若含 PRU 固件或动力学计算，须带载重测。])[
  #bus([HPM6800EVK 主站],[EtherCAT  /  CSP + CSV],[HPM6E6Y 关节从站])
  #v(3mm)
  #align(center,hint([以上为两端文档共同支持的模式，尚未见到这套主从组合在多轴实载下的联调数据。]))
  #v(6mm)
  #grid(columns:(1fr,1fr,1fr),gutter:7mm,
    kpi("1", "ms", [例程默认配置的 PDO 周期],size:25pt),
    kpi("< 40", "µs", [文档标称最短 PDO 周期],size:25pt),
    kpi("< 3", "µs", [文档标称 DC 时钟抖动],size:25pt))
  #v(5mm)
  #text(size:12pt)[后两项受主从硬件条件制约，不能直接折算成整机控制延迟；选型需按实机轴数同时跑通信与计算，看最慢一轴的更新时刻。]
  #v(3mm)
  #hint[补充：若实机只需多轴脉冲控制，另有 GD32H759 插补 + FPGA 发脉冲的国产方案，但不等同于替代 AM2434 的工业总线子系统。]
]

#slide([迁移路径], [国产替代  /  按实机接口选型],
  [资料：#link(servo)[关节从站]　·　#link(master)[电机主站]　·　#link("https://www.hpmicro.com/product-center/microcontroller/hpm6p00")[HPM6P00]　·　#link("https://www.ti.com/tool/TIDM-02006")[TI 分布式 FSI]　·　#link(drive)[ESC 授权]　·　#link("https://github.com/hpmicro/hpm_sdk/blob/main/samples/ethercat/ecat_cia402/README_zh.rst")[SSC 工具要求]],
  [国产方案功能上已能跑通；但原板替代、时序达标与供应链自主分属不同门槛，需按实机逐项验收。])[
  #clean-table(columns:(1.12fr,1.6fr,2.1fr),
    [实机接口（待核实）],[优先验证方案],[关键验收项],
    [*EtherCAT 位置 / 速度*],[保留原主站，先替换单关节],[PDO 映射、编码器适配、多轴同步更新与故障恢复],
    [*EtherCAT 转矩*],[基于工业伺服 CST 方案起步],[主站转矩下发能力，以及电流反馈、限幅与带宽],
    [*CAN-FD*],[评估 HPM6P81（不带 EtherCAT 从站）],[收发器、协议格式、满载仲裁延迟与时间同步],
    [*FSI / 定制 PRU*],[暂留原链路，单独评估替换代价],[能否复现帧时序与多轴偏斜补偿，或改做两端链路])
  #v(4mm)
  #grid(columns:(1fr,1fr),gutter:10mm,
    hint([*验证顺序*　原系统基线 → 单关节替换 → 换主站配已知从站 → 全轴联调，同负载比误差、抖动、功耗与 BOM。]),
    hint([*自主口径*　先楫 ESC 含倍福授权，SDK 例程另需 SSC 工具；若项目对 IP、流片、封测有自主限制，需逐项核清。]))
]

#slide([关节软硬件分工], [架构取舍  /  关节要不要 CPU],
  [资料：#link("https://www.analog.com/en/products/tmc4671.html")[ADI TMC4671]　·　#link("https://github.com/hpmicro/hpm_sdk/blob/main/samples/motor_ctrl/bldc_foc/README_zh.rst")[先楫 FOC 示例]　·　#link("https://www.ti.com/tool/TIDA-010948")[TI TIDA-010948]　·　上期 foc-2026-11-23 / README.md],
  [关节需要本地闭环，但固定控制律不非得配通用 CPU；留 CPU 的理由在于算法迭代、参数标定与故障处理。])[
  #grid(columns: (1fr,1fr,1fr), gutter: 8mm,
    card([纯硬件伺服])[
      #heavy([TMC4671],size:19pt)

      伺服环路全由硬件完成，无需通用核逐拍介入，但改动控制律会受硬件定型限制。
    ],
    card([小核 + 硬件外设])[
      #heavy([HPM6E],size:19pt)

      电流环支持软硬件切换：固定环路下放给外设，补偿、辨识和模式切换留给软件。
    ],
    card([多轴集中算])[
      #heavy([AM243x],size:19pt)

      TI 参考设计用单颗 R5F 在 62.5 µs 内跑 6 轴 FOC，落地时要一起算清总线与同步开销。
    ])
  #v(7mm)
  #block(width:100%,inset:4mm,fill:rgb("#e5eee9"))[
    *参考数据*　#link("https://www.ti.com/tool/TIDM-02007")[TI 双轴参考设计] 在 F2837x 上测得 1.02 µs PWM 更新延迟（仅供参考，非实机 F28P650 数据）；#link("https://github.com/hpmicro/hpm_sdk/blob/main/samples/motor_ctrl/bldc_foc/src/bldc_foc.c")[先楫 SDK] 例程配了 20 kHz 电流环，速度环、位置环分别按 1/5、1/20 分频运行。]
]

#slide([单轴计算预算], [自研评估  /  上期 ODrive FOC],
  [依据：2026-12-04 / foc-2026-11-23 / README.md、foc.cpp　·　25,122,090 拍 ÷ 2,000 次（含循环与校验）　·　按 50 MHz / 20 kHz 估算],
  [算术上须砍掉 80.1% 耗时才能跑进 20 kHz；先做定点基线与分段计时，摸清热点再决定加什么硬件。])[
  #grid(columns:(1fr,86mm),gutter:12mm,align:horizon,[
    #heavy([RV32IM 软浮点现状],size:18pt)
    #v(4mm)
    #grid(columns:(1fr,1fr),gutter:5mm,
      kpi("12,561","拍",[实测平均耗时],color:orange,size:27pt),
      kpi("2,500","拍",[20 kHz 单周期满预算],size:27pt))
    #v(4mm)
    #grid(columns:(2500fr,10061fr),rect(width:100%,height:5mm,fill:teal),rect(width:100%,height:5mm,fill:orange))
    #v(3mm)
    #hint[50 MHz ÷ 20 kHz = 2,500 拍；当前测试用预生成电流，未计 ADC、通信与 PWM 等待，也不含电机模型。]
  ],block(fill:ink,inset:6mm,width:100%)[
    #label([至少需压缩的耗时],color:dim)
    #v(2mm)
    #heavy([80.1%],color:mint,size:35pt)
    #v(2mm)
    #label([1 − 2,500 / 12,561],color:white)
    #v(4mm)
    #text(fill:white,size:12pt)[按阿姆达尔定律，单热点若低于 80.1%，做到 0 拍也不够。源码开方占 8 轮牛顿迭代，但需先同三角插值、限幅、SVPWM 分开计时再下结论。]
  ])
]

#slide([采样到输出], [自研假设  /  定时触发控制通路],
  [拟议实验　·　示意图仅标先后关系，非实测波形　·　上期 foc.cpp 中的相位补偿常数并非 nzea 实测延迟],
  [对照退出条件明确：若优化软件已达标，专用通路又省不下多少面积、能耗或时序裕量，就不做。])[
  #grid(columns:(144mm,1fr),gutter:10mm,align:horizon,[
    #heavy([同一 PWM 锁存窗口下，对比资源争用与隔离路径],size:16pt)
    #v(5mm)
    #block(width:144mm,height:50mm)[
      #for (x,t) in ((29mm,[采样]),(91mm,[锁存]),(134mm,[下次锁存])) {
        at(x - 8mm,0mm,label(t))
        at(x,7mm,line(end:(0mm,38mm),stroke:0.6pt + slate))
      }
      #for (y,t,ready,latch,c) in ((17mm,[有争用],104mm,134mm,orange),(36mm,[定时隔离],76mm,91mm,teal)) {
        at(0mm,y - 2mm,heavy(t,size:12pt,color:c))
        trace(((29mm,y),(ready,y)),c,width:4pt)
        trace(((ready,y),(latch,y)),c,width:1.4pt,dash:"dashed")
        dot(ready,y,1.6mm,c)
        dot(latch,y,2mm,ink)
        at(ready - 5mm,y + 3mm,label([就绪],color:c))
      }
    ]
    #hint[实线为采样到计算就绪，虚线为等待锁存；一旦错过锁存点，执行器沿用上一拍旧值。]
  ],[
    #card([候选对照])[
      同精度、同主频下并排对比：优化单发射、双发射、算术扩展指令、小核 + 定时触发外设。]
    #v(3mm)
    #card([验收口径])[
      扫中断与 DMA 干扰时机，统计错过锁存次数、抖动和电流误差；达标后再比同工艺面积与单周期能耗。]
  ])
]

#slide([多节点仿真], [相关工作  /  多节点与虚拟时间],
  [资料：#link("https://github.com/firesim/firesim")[FireSim] · #link("https://github.com/firesim/firesim/blob/main/docs/Advanced-Usage/Manager/Manager-Configuration-Files.rst")[拓扑与延迟配置]　·　#link(renode)[Renode / Ibex] · #link("https://github.com/renode/renode-docs/blob/master/source/advanced/time_framework.md")[虚拟时间]　·　#link("https://research.simbricks.io/documents/22sigcomm_simbricks.pdf")[SimBricks §§5–6]　·　R1 / report.md],
  [多颗独立 RTL 联网与虚拟时间调度已有现成方案；remu 跑通了双节点收发，尚未做到多 RTL 周期级协同。])[
  #clean-table(columns:(0.85fr,1.65fr,1.55fr,1.6fr),
    [平台],[RTL 覆盖范围],[时间推进方式],[可借鉴 / 定位],
    [*FireSim*],[Rocket / BOOM 核；自带 64 节点网络配置],[按目标周期显式配置链路与交换延迟],[适合大规模 RTL 联网，但需另接关节模型],
    [*Renode*],[官方单节点例程已用 Verilator 跑通 Ibex BIOS],[多机虚拟时间与同步步长（需核对 stall 计数）],[优先验证其多节点调度，尝试接入 nzea],
    [*SimBricks*],[论文里主机跑 gem5 / QEMU，网卡为 RTL],[按消息时间戳与链路最小延迟做点对点同步],[同步规则可用于延时链路，不适用零延迟邮箱],
    [#heavy([remu],color:teal,size:13pt)],[R1 跑的是双内置 ISA 节点；另支持 nzea RTL],[中断与 I²C 收发正确，尚未验证送达时刻],[留作应用负载、后端比对与轨迹采集层])
  #v(4mm)
  #hint[区分三类仿真：单 SoC 多核、多颗独立 RTL、多实例 ISS。remu（9a03ffd）因进程全局 DPI 通道，目前最多挂 1 个 nzea 节点。]
]

#slide([机器人闭环], [相关工作  /  RoSÉ · ISCA 2023],
  [#link(rose)[RoSÉ Fig. 6、Fig. 16 与 §5.5]　·　#link("https://github.com/ucb-bar/RoSE")[公开代码]　·　ResNet14 隧道飞行任务，条长为“请求图像→DNN 输出”的仿真耗时（非纯推理耗时）],
  [同步间隔太粗本身就会把轨迹带偏；后续计时必须把 CPU 耗时、链路延迟和同步等待三笔账拆开。])[
  #grid(columns:(1fr,1fr),gutter:13mm,align:horizon,[
    #heavy([FireSim　↔　AirSim],size:21pt)
    #v(3mm)
    用 Rocket / BOOM 加 Gemmini 跑高层感知控制，AirSim 推进物理并回传图像，底层飞控由 SimpleFlight 负责。
    #v(5mm)
    #card([与本期 R4 的边界])[
      RoSÉ 把 RTL 执行与物理环境闭环同步；本期 R4 还是固定序列开环回放，晚 16 ms 是人为注入，关节状态暂不影响下一条指令。]
  ],[
    #heavy([只调大同步间隔的影响],size:16pt)
    #v(3mm)
    #grid(columns:(29mm,1fr,24mm),column-gutter:2mm,row-gutter:4mm,align:horizon,
      label([同步周期]),label([请求到输出]),label([耗时]),
      ..((10,130),(20,140),(100,200),(400,400)).map(((cycles,ms)) => (
        label(str(cycles) + " M",color:ink,size:12pt),
        rect(height:6mm,width:ms / 400 * 100%,fill:if ms == 400 { orange } else { teal }),
        heavy(str(ms) + " ms",size:12pt))).flatten())
    #v(5mm)
    #hint[初态和控制器完全相同，只放宽同步间隔就会导致轨迹发散（右图毫秒数仅说明同步误差，不对应机械臂）。]
  ])
]

#slide([成本与控制质量], [相关工作  /  PPA 与闭环评估],
  [资料：#link("https://arxiv.org/html/2410.12142v4")[Accelerated-TinyMPC §§5.1–5.4]　·　#link("https://arxiv.org/html/2505.16682v1")[MEbots]　·　#link(rose)[RoSÉ]　·　nzea / synth/flow/sta.nu　·　R3、R4 报告],
  [最终要比的是“满足控制指标的最小硬件代价”：性能、面积、能耗必须来自同一份 RTL，不能跨平台拼数。])[
  #grid(columns:(1fr,1fr),gutter:12mm,
    card([Accelerated-TinyMPC])[
      用 RTL 测性能、ASAP7 综合估面积，但闭环功耗是用已流片的 Cygnus 芯片接 PyBullet 实测的，不能直接套用到其他 RTL 候选上。],
    card([MEbots])[
      联合 GVSoC、MESSY 和 Webots 做处理器、电机与电池的整机能耗建模；整机能量账法可借鉴，但其处理器侧是指令集模型，非综合后的 RTL。])
  #v(6mm)
  #clean-table(columns:(0.85fr,1.55fr,1.65fr,1.6fr),
    [阶段],[执行与通信],[物理闭环],[PPA 核算],
    [*目前*],[上期单核计时，R1 双节点收发],[Host 回放并记录实际关节位置],[已有综合与 STA 流程，尚未测功耗],
    [#heavy([下一步],color:teal,size:12pt)],[逐拍取 RTL 周期数与链路送达时刻],[按时刻生效，实测反馈参与下次计算],[同工艺同负载，一并计入存储、互连与外设])
]

#slide([待确认与下一步], [后续计划  /  最小闭环验证],
  [依据：R1–R4、上期 RTL 计时、Renode Ibex 例程与 RoSÉ Fig. 16　·　以下为拟推进实验，尚未完成适配与功耗评估],
  [先用单节点验 Renode 能否复现逐拍时序：能就复用其调度，remu 专注负载、后端校验与物理闭环，不重造调度器。],dark:true)[
  #heavy([采样　→　计算就绪　→　消息送达　→　锁存生效　→　状态反馈],color:mint,size:19pt)
  #v(6mm)
  #grid(columns:(1fr,1fr),gutter:13mm,
    card([01　单 RTL 节点对表],color:mint)[
      同一份 nzea 程序，一边直跑逐拍 RTL，一边接入 Renode；故意制造已知 stall，并让消息卡在锁存边界附近送达。

      按指令编号逐条核对 RTL 拍数、消息顺序和锁存结果；一旦对不上，直接定位首个分叉点。
    ],
    card([02　闭合 Panda 外环],color:mint)[
      同初态、同扰动下，对比无延迟、固定均值延迟、逐拍 RTL 延迟三组，均由实时读回状态重算下一条指令。

      固定控制周期，单独加密同步间隔与物理步长做收敛检查；若排序随步长变化，先排仿真误差。
    ])
  #v(5mm)
  #text(fill:apricot,weight:"bold")[待向机械臂组确认]　物理链路、控制模式（位置/转矩）、PWM 锁存时刻与误差容限；另注：Panda 的 2 ms 位置伺服不能用来验证微秒级电流环，电流环需另接电机电气模型或台架数据。
]
