# remu

[English](README.md) | **简体中文**

**remu** 是一套用 **Rust** 编写的 **RISC-V** 执行与调试框架。它将交互式前端与可插拔的 CPU 模拟器结合，支持与参考模型 **差分测试（difftest）**，并提供 **周期精确的 RTL 协同仿真** 后端（cosim，基于 Verilator）。

> **子模块说明：** 本仓库是更大项目 **[chip-dev](https://github.com/CodeWenjiu/chip-dev)** 中的 **git submodule**。受 **workspace / 路径依赖** 等限制，目前 **不能作为独立仓库完整跑通**。若要在本地 **构建与测试**，请 **整体拉取 [chip-dev](https://github.com/CodeWenjiu/chip-dev)（含 submodule）**，例如 `git clone --recursive https://github.com/CodeWenjiu/chip-dev.git`，并在该顶层工程下使用；**不要**只单独 clone `remu` 期望一键可用。

---

## 致谢

本项目在设计与思路上 **参考并受益于 [NEMU](https://github.com/NJU-ProjectN/nemu)**（南京大学教学用 ISA 模拟器）。单步执行、状态查看、上板与 bring-up 等与 NEMU 生态相近的流程，对 remu 的形态影响很大。**感谢 NEMU / Project-N 的作者与社区** 提供的优秀参考实现与文档。

---

## 性能

解释器核心针对 **稳态执行** 做了深度优化：译码分发是**单一扁平跳转表**；指令缓存让执行直接引用缓存行（省去栈物化）；PC 在批量运行中全程驻留寄存器；热路径访存走软件 TLB（addend 形式），命中路径不构造任何错误。

内置基准是 **`crates/app/bins/microbench`**（移植自 [AM microbench](https://github.com/NJU-ProjectN/am-kernels) 套件），以参考 CPU 的分数为基准。在作者的笔记本（Core Ultra 5 125H）上：

| 模拟器   | microbench `ref` 分数 | guest 墙钟 |
|---------|----------------------:|-----------:|
| **remu** | **约 3800**            | 约 4.5 s   |
| Spike    | 约 3700（开启 `--real-time-clint`） | 约 7 s |

> 两个模拟器的原始 host cycles 相差约 10%。旧版 README 曾报告 Spike 快 2-3 倍——那是 **Spike 默认 mtime 按指令数推进** 造成的假象（guest 报时比墙钟快约 3.5 倍）。`just run-app … --platform spike` 现在会传 `--real-time-clint`，使 guest 时间跨平台可比。

分数会随 CPU 频率策略（注意 `scaling_governor`）、编译器与负载波动，仅作参考。若要做与频率无关的对比，请用 `perf stat -e cycles` 统计运行周期。

**复现方式**（本仓库内）：

```nu
just run-app microbench target=riscv32im app-args=ref --batch
just run-app microbench target=riscv32im app-args=ref --platform spike
```

---

## 架构：前后端解耦与可插拔后端

remu 将 **调试器 / CLI（前端）与执行引擎（后端）分离**：

- **多种模拟器** 可作为后端接入：`remu`（内置 Rust ISA 模型）、`spike`（随仓库提供的 C++ 参考实现）、`cosim`（Verilator RTL 协同仿真）。
- 内置 **差分测试（difftest）**：DUT 与 **参考模型** 同步推进，对比寄存器与内存状态，尽早发现语义偏差（每个 node 用 `difftest=remu` / `difftest=spike`）。
- **硬件 / RTL** 通过 `cosim` 运行。Verilator 生成的周期模型经 DPI 与 remu 交换数据，复用同一套调试和差分测试流程。
- `platform=none` 可在不带模拟器的情况下运行前端（例如仅调试命令）。

这样在更换或组合 **快速功能级模型**、**周期精确 RTL** 与 **黄金参考模型** 时，交互与调试流程可以保持稳定。

---

## 支持的 ISA

仅 **RV32**（每个 node 默认 `isa=riscv32i`）：

| `isa` 示例 | M | 向量（Zve32x，VLEN 128） |
|-------------|---|-------------------------|
| `riscv32i` / `rv32i` | | |
| `riscv32im` / `rv32im` | ✓ | |
| `rv32i_zve32x_zvl128b` | | ✓ |
| `rv32im_zve32x_zvl128b` | ✓ | ✓ |

完整矩阵与 target 字符串处理见 [`crates/app/hal/README-targets.md`](crates/app/hal/README-targets.md)。

---

## 仓库结构概览

| 目录 | 作用 |
|------|------|
| [`crates/nzea`](crates/nzea/dsl/README.md) | 硬件描述语言、CIRCT 绑定和波形元数据 |
| [`crates/rtl`](crates/rtl/core/README.md) | Core、Tile、FPGA 设计与 `rtl_cli` 生成器 |
| `crates/{bench,probe,pulse}` | 性能数据、板级调试和波形分析 |
| `crates/remu/macro` | 软件与硬件共用的 `remu_macro` |
| `crates/remu/tui` | 交互面板与批处理脚本，负责选择 CPU、协调 `continue all` 和 `stop`、接入共享设备 |
| `crates/remu/debugger` | 每个 CPU 对应一个 `Debugger`，拥有独立的工作线程、调试命令和停止标志 |
| `crates/remu/harness` | 每个调试器对应一个 `Harness`，在该线程中执行 DUT 和可选的 difftest 参考模型 |
| `crates/remu/simulator` | 模拟器抽象与具体后端：`remu/`、`spike/`、`cosim/` |
| `crates/remu/{state,types,isa}` | 体系结构状态、总线/设备、ISA 类型 |
| `crates/app/{hal,libs,bins,rcore,xtask}` | 嵌入式 HAL（`riscv-rt`、`embedded-hal`、`embedded-io` 等）、rCore、`xtask` 与可运行的 `no_std` 应用：`hello_world`、`collection`、`display`/`shader`、`microbench`、`mnist`、`nes`、`slint` — [English](crates/app/hal/README.md) · **[crates/app/hal/README_zh.md](crates/app/hal/README_zh.md)** |

`remu_state` 的总线模型包含内存区域与设备（UART 16550、SiFive test finisher、CLINT，基于 winit 窗口的交互式 `display` / `mouse` / `keyboard`，跨 node 的 `mailbox` FIFO（RX-ready 线为机器外部中断），以及带内置寄存器 target 的字节级 I2C 总线）。设备与内存配置可通过 `--dev-base` / `--mem-base` 从文件加载。

---

## 环境与工作流（Nix、direnv、just）

**推荐开发环境由 Nix 提供**（[`flake.nix`](flake.nix)）：**Rust nightly**（含 `rust-src`、`clippy`、`rust-analyzer`、`llvm-tools-preview`）、**RISC-V bare-metal 目标**（`riscv32i` / `im` / `imac-unknown-none-elf`）、**Verilator**、**clang/libclang**、**mold**、**qemu**、**Nushell**、**`just`** 等。

从仓库根目录进入 `nix develop` 即可生成 RTL、运行 cosim 并执行完整测试。只使用软件模型或 Pulse 时可进入 `nix develop .#software`，无需安装 CIRCT。首次使用 Spike 前请执行 `git submodule update --init --recursive`。

```nu
just build
just dump --target core --isa riscv32im --flow verilator
just test
just run-app microbench target=riscv32im backend=cosim difftest=remu app-args=test --batch
```

### Nix + direnv

1. 安装启用 **flakes** 的 [Nix](https://nixos.org/download.html)（在 `nix.conf` 中设置 `experimental-features = nix-command flakes`）。
2. 安装 [direnv](https://direnv.net/)，并在 **shell 里完成 hook**（bash/zsh/fish 等）。
3. 可选：[nix-direnv](https://github.com/nix-community/nix-direnv)，加快 dev shell 加载。
4. 克隆仓库并 **`cd` 到根目录**，在提示时执行一次 **`direnv allow`**。根目录 **`.envrc`** 使用 **`use flake`**，进入目录时会自动载入 flake 开发环境。

**不用 Nix 时：** 需自行准备兼容的 **Rust nightly**（本仓库 **Edition 2024**）、相同的 **RV32 bare-metal** 目标及主机工具；**以 flake 为准**。

### just

日常命令通过 **[just](https://github.com/casey/just)** 执行，配方写在根目录 [`justfile`](justfile)。配方和 `xtask print` 生成的程序均使用 Nix 提供的 Nushell（`nu --no-config-file`），你仍可在任意终端 shell 中调用 `just`。

| 命令 | 作用 |
|------|------|
| `just` | 列出所有配方 |
| `just build` | 调试构建：`cargo build -p remu_tui` |
| `just run -- 参数…` | **release** 运行 `remu_tui`，带 `RUST_BACKTRACE=1` |
| `just dev -- 参数…` | **debug** 运行 `remu_tui`，带 `RUST_BACKTRACE=1` |
| `just build-app APP [TARGET]` | 通过 **xtask** 构建嵌入式包 `app_{APP}`（默认目标 `riscv32i`） |
| `just run-app APP…` | 每个 CPU 构建一个应用并在 remu 下运行；per-CPU 键：`target`、`backend`、`difftest`、`sim-opt`（`TARGET` 见 [`crates/app/hal/README-targets.md`](crates/app/hal/README-targets.md)，如 `riscv32im_zve32x_zvl128b`） |
| `just clean-app` | 删除 `target/app` 与 `target/app_zve32x` |
| `just clean-all` | `cargo clean` |

示例：

```nu
just run -- --help
just run-app hello_world
just run-app mnist target=riscv32im_zve32x_zvl128b
just run-app hello_world timer --batch    # 两个 node，各一个 app
just run-app comm_test app-args=mailbox:tx target=riscv32i comm_test app-args=mailbox:rx target=riscv32im --batch    # 每个 node 自己的 target
just run-app microbench target=riscv32im backend=cosim difftest=remu app-args=test sim-opt=watchdog=3x5 --batch
just run-app comm_test app-args=mailbox:tx comm_test app-args=mailbox:rx --batch    # 跨 node mailbox + RX 中断
just run-app comm_test app-args=i2c:tx comm_test app-args=i2c:rx --batch    # 跨 node I2C
```

**`run-app` 平台选择：** `--platform` 配方参数会路由到不同的运行方式：

| `--platform` | 行为 |
|--------------|------|
| `remu`（默认） | 在 `remu_tui` 下用内置模拟器运行 |
| `spike` | 构建 Spike 适用的 ELF 并用原生 `spike` 二进制运行（带 `--real-time-clint`） |
| `qemu` | 用 `qemu-system-riscv32` 运行 |
| `host` | 在宿主机上原生运行应用（Rust `std`），不经过模拟器 |

**`run-app` 参数：** 配方使用显式选项；先写应用名，再跟选项。

| 参数 | 作用 |
|------|------|
| `--dev` | 宿主 `remu_tui` 用 **debug** 版；嵌入式 `app_*` 仍为 `--release` |
| `--batch` | 非交互：加上 `--batch --startup continue all` |
| `-- REMU_ARGS…` | 额外参数透传给 `remu_tui`（如 `--startup`、另一个 `--node`） |

每个 `APP` 就是一个自包含的 CPU；后面的 `KEY=VALUE` 参数都属于它：`target`、`backend`、`difftest`、`app-args`、`sim-opt`，没有共享的运行期默认值。

在 `remu` 平台重复运行时，构建输入未变就自动复用宿主程序和各节点 ELF；产物缺失或输入变化时自动交给 Cargo 检查。只切换 `--batch`、`difftest` 或 `sim-opt` 不需要重新构建。

使用 `just run-app` 时指定 `backend=cosim`，直接传入 `--node` 时指定 `platform=cosim`。默认运行 core，可用 `sim-opt=target=tile` 或 [外部核](subjects/README.md) 切换设计。cosim 按需调用本工作区的 `rtl_cli`，用 Verilator 构建动态库。

cosim 在 `target/remu-so/cosim/<target>/<isa>/` 下分别校验生成的设计和 Verilator 动态库。日志中的 `generation=hit` 和 `cache=hit` 分别表示复用了生成结果和动态库。重新生成的 RTL 和元数据相同时，可以直接复用动态库。core 和 tile 从固件 ELF 的入口开始执行，未加载固件时使用节点的初始 PC。

用 `just pulse --wave <文件> info` 查看波形信息。回放时若录制了波形，可用 `just pulse-run <运行目录> <指令退休序号>` 查看对应时钟上升沿前的信号值。运行目录里有信号元数据时会自动加载。

示例：在 **remu** 上以 `ref` 规模非交互跑 **microbench**：

```nu
just run-app microbench target=riscv32im app-args=ref --batch
```

示例：以 **Spike** 为 difftest 参考跑 **mnist**：

```nu
just run-app mnist target=riscv32im_zve32x_zvl128b difftest=spike
```

示例：两个 node，并打开 difftest：

```nu
just run-app hello_world target=riscv32im difftest=remu timer target=riscv32im difftest=remu --batch
```

### 直接使用 Cargo（在已载入的环境中）

```nu
cargo build --release -p remu_tui
cargo run -p remu_tui --release -- …
```

---

## 许可证

各组件许可证可能不同（例如随仓库提供的 Spike 自带 `LICENSE`）。请以各 crate 与第三方子树中的说明为准。

---

*本文档在 AI 辅助下编写，可能存在错漏；重要信息请以源码与实际测试为准。*
