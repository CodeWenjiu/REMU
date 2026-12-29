# 报告目录

按周组织：目录名是该周周五的日期；周报文件放在周目录根，当周材料按 `<主题>-<日期>` 分目录。

| 周 | 目录 | 内容 |
|---|---|---|
| W45 | `2026-11-06/` | 周报 `main.typ` / `main.pdf` |
| W46 | `2026-11-13/` | `benchmark-standards.md`：bench 测量契约 |
| W47 | `2026-11-20/` | 周报与导师 `guidance.md`；`bench-2026-11-18/`（core / tile / tile-nocache）、`bench-2026-11-19/`（加 Ibex） |
| W48–W49 | `2026-12-04/` | 双周周报 `main.typ` / `main.pdf`（覆盖 11-23–12-04）；素材 `notes.md`；`foc-2026-11-23/`（ODrive FOC 实测）；`robot_ik-2026-11-25/`（SERL 轴孔装配负载）；`sensing-and-questions.md`（传感链路带宽账与待确认问题） |
| W50–W51 | `2026-12-18/` | [周报](2026-12-18/main.typ) / `main.pdf`：跨节点通信、Panda 跟踪误差与延迟对照、关节控制器选型 · [Research notes](2026-12-18/notes.md) · [remu tasks](2026-12-18/remu-2026-12-15/README.md) · [Joint controllers and prior work](2026-12-18/related-work-2026-12-15/README.md) · [MuJoCo audit and experiments](2026-12-18/mujoco-2026-12-15/README.md) |

约定：

- 周目录用该周周五的日期，和 `weekly-YYYY-MM-DD` 的旧命名对应；
- 双周报告放在后一周的目录，封面写明覆盖范围；
- `*.pdf` 由 `report/.gitignore` 忽略，需要时本地用 `typst compile` 生成。
