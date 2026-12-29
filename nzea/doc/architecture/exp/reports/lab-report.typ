// Shared layout for the UCAS computer-architecture lab reports.
// The visual language follows the course's LaTeX template: A4, 2 cm side
// margins, 2.5 cm top/bottom, a centred two-line title, the info fields and
// the three submission notes on page 1, then the same four sections.

#let wave-plugin = plugin("wave.wasm")

// Waveform figure: the dump may be VCD or FST; the wasm plugin samples the
// tick window and returns an SVG, so the build invokes no external tool.
#let wave(
  path,
  scope,
  signals,
  at: none,
  px: 6,
  caption: none,
) = figure(
  image(
    wave-plugin.render(
      read(path, encoding: none),
      bytes(json.encode((
        scope: scope,
        signals: signals,
        at: at,
        px: px,
      ))),
    ),
    format: "svg",
    width: 100%,
  ),
  caption: caption,
)

#let ink = luma(20)
#let muted = luma(90)
#let rule = luma(150)
#let code-bg = luma(246)

#let field(value, width: 30mm) = underline[#box(width: width, align(center)[#value])]

#let dbox(label, width: 27mm, height: 11mm, fill: luma(246)) = block(
  width: width,
  height: height,
  inset: 2pt,
  radius: 1.5pt,
  fill: fill,
  stroke: 0.6pt + luma(90),
  align(center + horizon, text(size: 8.5pt)[#label]),
)

#let darrow() = align(center + horizon, text(size: 13pt, fill: muted)[→])

#let lab-table(columns: auto, ..args) = table(
  columns: columns,
  stroke: (x, y) => if y == 0 {
    (bottom: 0.8pt + ink, top: 0.4pt + rule)
  } else {
    (bottom: 0.4pt + luma(215))
  },
  inset: (x: 3mm, y: 2mm),
  fill: (x, y) => if y == 0 { luma(240) } else if calc.odd(y) { white } else { luma(250) },
  ..args,
)

#let lab-report(
  lab-num: 1,
  lab-name: "",
  hours: "______",
  student: "林锦晖",
  student-id: "2026E8013282144",
  major: "计算机科学与技术",
  body,
) = {
  assert(
    hours != "______",
    message: "lab-report: set hours (实验所耗时间)",
  )
  set page(
    paper: "a4",
    margin: (x: 2cm, y: 2.5cm),
    numbering: "1",
    header: context {
      if counter(page).get().first() > 1 {
        set text(size: 8.5pt, fill: muted)
        grid(
          columns: (1fr, auto),
          [计算机组成原理（研讨课）实验报告],
          [实验项目 #lab-num · #lab-name],
        )
        v(-2.5mm)
        line(length: 100%, stroke: 0.4pt + rule)
      }
    },
  )
  set text(font: ("New Computer Modern", "Noto Serif CJK SC"), size: 11pt, fill: ink)
  set par(leading: 0.7em, justify: true)
  set figure(supplement: [图], kind: "figure")
  set heading(numbering: none)

  show heading.where(level: 1): it => {
    v(1em)
    text(size: 14pt, weight: "bold")[#it.body]
    v(0.4em)
  }
  show heading.where(level: 2): it => {
    v(0.7em)
    text(size: 12pt, weight: "bold")[#it.body]
    v(0.2em)
  }
  show raw.where(block: true): it => block(
    width: 100%,
    inset: 7pt,
    fill: code-bg,
    stroke: 0.5pt + rule,
    radius: 1.5pt,
    text(font: ("DejaVu Sans Mono", "Noto Sans CJK SC"), size: 8.5pt, it),
  )

  align(center)[
    #text(size: 18pt, weight: "bold")[中国科学院大学] \
    #v(1mm)
    #text(size: 15pt, weight: "bold")[《计算机组成原理（研讨课）》实验报告]
  ]

  v(6mm)

  align(center)[
    #grid(
      columns: (auto, auto, auto, auto, auto, auto),
      gutter: 4mm,
      align: horizon,
      [姓名], field(student, width: 28mm),
      [学号], field(student-id, width: 34mm),
      [专业], field(major, width: 34mm),
    )
    #v(2mm)
    #grid(
      columns: (auto, auto, auto, auto),
      gutter: 4mm,
      align: horizon,
      [实验项目编号], field(str(lab-num), width: 12mm),
      [实验名称], field(lab-name, width: 78mm),
    )
  ]

  v(5mm)

  text(size: 8.5pt)[
    #table(
      columns: (auto, 1fr),
      stroke: 0.5pt + luma(100),
      inset: (x: 4pt, y: 3pt),
      [注 1：], [撰写实验报告后以 PDF 格式保存到 SERVE CloudIDE 的 `cod-lab/reports` 目录下（`reports` 全部小写）。文件命名规则：`prjN.pdf`，其中 `prj` 与后缀 `pdf` 小写，`N` 为 1–4 的阿拉伯数字。PDF 文件大小控制在 5 MB 以内。],
      [注 2：], [使用 `git add` 及 `git commit` 将实验报告 PDF 添加到本地仓库 master 分支，并通过 `git push` 推送到实验课 SERVE GitLab 远程仓库 master 分支。],
      [注 3：], [实验报告模板下列条目仅供参考，可包含但不限定如下内容；实验报告中无需重复描述讲义中的实验流程。],
    )
  ]

  v(3mm)

  body

  v(6mm)
  text(size: 14pt, weight: "bold")[四、实验所耗时间]
  v(0.5em)
  text(size: 11pt)[在课后，你花费了大约 #underline[#box(width: 20mm, align(center)[#hours])] 小时完成此次实验。]
}
