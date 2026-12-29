---
name: weekly-report
description: nzea 周报与 Typst 幻灯片的写法：封面、正文标题、数字出处、目录与构建。写或修改 report/ 下的周报时使用。
---

# 周报

## 封面

不要自拟标题，也不要副标题。首页只写：

1. `<周五日期> 周报`，如 `2026-12-04 周报`；
2. 日期范围与署名，如 `2026.11.23 – 11.27 · nzea`；
3. `本周要点`，尽量简略，只保留关键词或极短短语，不写长句与完整论述。

不要在封面后加“要点扩展 / 指示对照 / 目录总览”类过渡页，第二页直接进入正文。

## 正文标题

用最短的功能词做导航：`测量口径`、`结果`、`开销分布`、`待确认与下一步`。

不写判断句、悬念句、带冒号的标题。

## 目录

- 周目录用该周周五的日期：`report/YYYY-MM-DD/`；
- 周报是周目录根的 `main.typ`；
- 当周素材放 `<主题>-<日期>/`，跨两周的拆开；
- 索引维护在 `report/README.md`。

## 数字

- 每个数字都要能指到出处：代码、实测输出、公开仓库的 config 或文档。
- 估算标成估算，写清推算依据；浮点前后的数字不要混用。
- 不编场景、不编参数；场景来自公开项目时写明仓库、文件与常量。

## 构建

- 编译：`nix develop --command bash -c 'typst compile report/<week>/main.typ'`。
- 逐页检查：`typst compile --format png --ppi 100 report/<week>/main.typ 'report/<week>/preview-{p}.png'`。
- 预览图看完即删；`*.pdf` 与 `preview-*.png` 由 `report/.gitignore` 忽略，不入库。

## 版式

- 16:9，页面 280 × 157.5 mm，字体 Noto Sans CJK SC；
- 复用 `report/2026-12-04/main.typ` 里的 `card` / `kpi` / `bar-row` / `clean-table`；
- 不要在每页底部加“→ 一句话总结 / 结论卡 / 小 tips”；页脚只保留极简的数据来源与参考出处行（提升可信度）。
