# 实验项目 1 / 2 报告源文件

两份报告用 Typst 生成，版式与 `doc/architecture/exp/ucas-cod-lab-report.zip`
里的 LaTeX 模板一致：A4、2 cm 左右边距、2.5 cm 上下边距、封面信息表、
三条提交说明和四节正文。

```sh
cd ~/project/chip-dev/nzea
nix develop --command bash -c 'typst compile doc/architecture/exp/reports/prj1.typ'
nix develop --command bash -c 'typst compile doc/architecture/exp/reports/prj2.typ'
```

生成的 `prj1.pdf` / `prj2.pdf` 复制到课程仓库：

```sh
mkdir -p ~/project/capd-lab/reports
cp doc/architecture/exp/reports/prj1.pdf ~/project/capd-lab/reports/
cp doc/architecture/exp/reports/prj2.pdf ~/project/capd-lab/reports/
```

报告里的姓名、学号、专业目前填的是：

- 姓名：林锦晖
- 学号：2026E8013282144
- 专业：计算机科学与技术

实验耗时在 `prj1.typ` / `prj2.typ` 的 `hours:` 参数里，当前是空白下划线。

波形图由 `wave_svg.py` 从课程 testbench 的 VCD/FST 生成：

```sh
nix develop --command bash -c 'cargo build --release --quiet -p pulse_cli'
nix develop --command bash -c '
  python3 doc/architecture/exp/reports/wave_svg.py \
    --pulse target/release/pulse_cli \
    --wave ~/project/capd-lab/fpga/sim_out/alu/dump.vcd \
    --scope alu_test --signals ALUop,A,B,Result,CarryOut,Overflow \
    --at 5330-5410 --out doc/architecture/exp/reports/assets/alu_add.svg'
'
```

其余波形窗口与信号名见 `wave_svg.py` 的调用记录和报告正文。
