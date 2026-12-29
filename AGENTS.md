# 仓库指南

> **Implementation: Rust + CIRCT.** `just dump`, `just sta`, `just lab` and `just test` use the root Cargo workspace. See `crates/rtl/core/README.md` for flags and verification, and `crates/nzea/dsl/README.md` for the RTL API.

## 项目结构与模块组织

- `crates/nzea/` contains the language and its tooling; `crates/rtl/` contains the hardware designs and generators.
- `crates/nzea/circt` → `crates/nzea/dsl` → `crates/rtl/core` → `crates/rtl/cli`: MLIR/CIRCT bindings, Rust hardware DSL, designs and command-line generators. `crates/nzea/test` provides lowering and simulation helpers.
- Each package owns its `tests/`. Shared assembly programs live in `crates/rtl/core/tests/asm/`, HardFloat sources in `crates/rtl/core/src/fp/`, and Vivado scripts and simulation scenarios in `crates/rtl/fpga/`.

| 模块 | 用途 |
|--------|---------|
| `crates/rtl/common/src/` | LiteBus, fabric, CDC, buffers, FIFO, arithmetic, shared signals and statistics |
| `crates/rtl/platform/src/` | Peripheral map, MMIO ranges and timing constants, without device implementations |
| `crates/rtl/device/src/` | UART, CLINT, timers, finisher, local RAM and peripheral bridges |
| `crates/rtl/cache/src/` | Cache 实现（I-Cache、D-Cache：`config`/`backend`/`lookup`/`replace`/`path`） |
| `crates/rtl/core/src/` | CPU pipeline (`front/`, `middle/`, `back/`), `CoreConfig`, `CorePolicy`, `Core` and `NzeaCore` |
| `crates/rtl/tile/src/` | `NzeaTile`, address map and shared fabric assembly |
| `crates/rtl/sim/` | `SimCore`, `SimTile`, subject boundary and `dpi/` sources |
| `crates/rtl/fpga/src/` | FPGA 板级：`board.rs`（`BoardLogic` 板边界、复位与接线）、`clocks.rs`/`ip/clocking_wizard.rs`（`Clocks`、`ClockPlan`、`ClockingWizard`）、`boot.rs`（`BootDdr`/`Blinkers`）、`memory.rs`/`memory/`（`DdrPath`、CDC、adapter、XDC）、`ddr3.rs`/`ddr3/controller.rs`（DDR3 控制器）、`pads.rs`/`pads/`（`Top.sv`、`Bufg`、复位同步、DDR3 pad 原语与 XDC）、`boards/lxb_artix7.rs`（`BoardClock`/`BoardXdc`）、`xdc.rs`（`XdcRegistry`）、`ila.rs`（`ila::mark`/`ila::clock`、`ProbeTable` 与 ILA 脚本） |
| `crates/rtl/cli/src/` | CLI argument parsing and target dispatch (`main.rs`, `cache.rs`, `policy.rs`) |
| `crates/rtl/lab/src/` | Independent `rtl_lab` binary and course generators |
| `crates/pulse/` | 波形分析 CLI（info/scope/signal/value/property + 事件文件跨模块组合），替代 wavepeek；用法见 `.agents/skills/pulse/` |
| `crates/probe/` | FPGA 板级调试工具箱（UART load/reset/monitor，未来扩展 JTAG/ILA 控制），Rust crate；用法见 `.agents/skills/fpga-flow/` |
| `crates/bench/` | 基准结果工具（`bench_cli`：`collect` 把 remu 的 `stat json` 转成 `nzea-bench/1`，`plot` 出 SVG） |

### 依赖方向
```mermaid
flowchart TD
    circt[nzea_circt] --> dsl[nzea]
    circt --> test[nzea_test]
    dsl --> rtl[rtl_common]
    dsl --> lab[rtl_lab]
    rtl --> platform[rtl_platform]
    platform --> core[rtl_core]
    rtl --> cache[rtl_cache]
    rtl --> device[rtl_device]
    core --> tile[rtl_tile]
    cache --> tile
    device --> tile
    tile --> sim[rtl_sim]
    tile --> fpga[rtl_fpga]
    sim --> cli[rtl_cli]
    fpga --> cli
```
Arrows show the main dependency paths, from provider to consumer. Keep the core independent of cache, device, tile, simulation and FPGA implementations. `nzea_test` is a dev-dependency only.
配置的定义随消费它的模块走（`CoreConfig`/`CorePolicy` 在 `crates/rtl/core/src/lib.rs`，前端 BPU 配置在 `front/config.rs`，cache 配置在 `crates/rtl/cache/src/config.rs`，FPGA 时钟/板事实在 `crates/rtl/fpga/src/clocks.rs` 与 `crates/rtl/fpga/src/boards/`），没有中心汇总模块。

### 设计原则
1. 配置的定义随消费它的模块走（`CoreConfig`/`CorePolicy`、`BpuConfig`、`CacheConfig`、FPGA 时钟/板事实）；不重复定义。
2. 保持作用域明确：`CoreConfig`（XLEN、`CorePolicy`、`reset_pc`、扩展开关）随生成器结构体显式传给硬件模块；非核心流程选项（平台、时钟等）留在各层自己的参数里。
3. 将 CLI 关注点与硬件生成分离，使生成过程能被测试和工具复用。
4. 优先使用职责明确的小模块，而非多功能大文件。
5. 依赖版本集中在根 `Cargo.toml` 的 `[workspace.dependencies]`，各 crate 复用。
6. **禁止关键参数有默认值**。跨模块传递的配置参数（`clock_hz`、`cache`、`sim` 等）不得有 Rust 默认值；编译器必须强制每个调用点显式传参。`Default`/结构体默认值仅允许用于入口层的旗标类型（`Args`），且必须与所有下游签名保持一致（一处修改，全链路报错）。
7. **默认不写注释**（全仓适用，所有语言、所有模块）。代码自己说清"做什么"，注释不复述它。只有三类例外，且写每一条都要能说出它属于哪一类：
   1. **外部世界的事实**：手册/文档出处、时序数字、板上实测值、别人给定的协议约定——代码里读不出来的输入。
   2. **反直觉的约束或踩过的坑**：错法 + 为什么错 + 正确做法（例如两个看似无关的信号必须同域，或某个比较必须提前一拍）。
   3. **工具链/生成物的用法**：不照某个顺序调用就会失败、生成物名字与实例名的绑定关系之类。

   其余一律不写：不复述代码，不留注释掉的代码，不写分节横幅（`---- 状态机 ----` 之类），不写逐行旁白，不在源码里记“我改了什么”（那是提交信息的事）。写下的每一条都要能说出它属于上面哪一类；说不出就删掉。

8. Follow [RTL configuration validation](crates/rtl/README.md). Keep hardware constraints with their configuration, reuse the validator in the CLI and generators, and keep CLI resource limits at the entry point.
9. Follow [typed field access](crates/rtl/README.md#typed-field-access). Declare known ports and fields with `interface!` and `bundle!`, including optional members with `#[when(...)]`. Use Rust field access in RTL. Reserve name lookup for low-level bindings and layouts discovered at elaboration.
10. [Connect protocols as a whole](crates/rtl/README.md#connecting-protocols). Group signals that share a protocol and lifetime in a bundle, mark reverse paths with `Flipped`, and use one `.connect()` per link. Keep arbitration, conversion and independent controls explicit.

## 工作基线
Run `nix develop` before builds or verification. The shell provides Rust nightly, CIRCT/MLIR, Yosys, iEDA and `nu`, and exports `PDK_PATH` and `SRAM_PATH`.

项目提供 `flake.nix` 作为推荐开发环境，但 **recipe 和脚本中不得内嵌 `nix develop` 调用**。协作者应该能用自己的包管理器配置好环境后正常使用 `just` 和所有脚本。

## 构建、测试和开发命令
优先使用 `justfile` 而非临时命令。

- `just init`: fetch the locked Cargo dependencies and check the generators.
- `just dump <args>`: generate RTL in `build/<target>/<platform>/<isa>/`. Use `--outDir` to keep separate simulation and synthesis dumps.
- `just sta <args>`：生成综合产物并对网表跑 STA；需要 `PDK_PATH` 与 iEDA。
- `just clean-all`: remove `build/` and Cargo build outputs.
- `cargo check --locked -p rtl_cli`: check the generators.

### 运行测试
- `just test`: run all native RTL suites. `just test <package>` selects a Cargo package such as `rtl_core` or `rtl_cli`.
- `just test-match <package> <pattern>`: select tests by name substring.
- `just test-control`, `just test-issue-events`, `just test-fp-retire`, `just test-tcm`, `just test-arm-io`: run the firmware and integration checks.

Use descriptive test names in the owning package under `tests/`. For synthesis or STA flow changes, report the exact command and report paths.

### 仿真（xsim）
- `just fpga sim <name> [board] [isa] [wave]`：跑一个 xsim 场景（`crates/rtl/fpga/sim/<name>.sv`）；设计取自 dump 的 `filelist.f`，IP 的官方模型取自 `simfiles.f`，场景自检，失败非零退出。
- 给 `wave` 时场景把波形 dump 到运行目录（`<name>.vcd`），供 pulse 使用。

### remu difftest（跨仓库）
- remu 是独立仓库（`../remu`）。跑 difftest 时用 **remu 自己的 dev shell**（`cd ../remu && nix develop`）：remu 的运行依赖 zlib/lz4 只在其 `flake.nix` 里声明并导出 `LD_LIBRARY_PATH`，**nzea 的 flake 不含这两个**——用 nzea 的 shell 链接/运行 remu 会失败。
- 详细命令见 `../remu` 的 `justfile`/`README.md`。

## 编码风格与命名规范
遵循文件现有风格，不要重新格式化无关代码。Rust：`snake_case` 函数，`CamelCase` 类型。优先小模块。**注释按设计原则 7 收紧：默认不写，写一条要能说出它属于哪一类例外**；注释与文档仅英文（justfile 的注释除外——它是使用者的界面文档，用中文）。

**格式化**：Rust 用 `cargo fmt` + `cargo clippy`。

## 仓库特定规则
- 不要解压 JAR/归档到仓库目录；用 `jar tf` 或解压到 `/tmp`。
- 注释和文档仅英文（justfile 的注释除外——它是使用者的界面文档，用中文）。
- **justfile 的注释分两层**：紧贴 recipe 的那一行是它的说明，`just --list` 和编辑器的自动提示会原样显示它——一句话说清“做什么”，不写原因、前置条件或用法细节。更长的解释写成与 recipe **隔一个空行**的块注释（空行让它不再成为提示文本），或放进文件顶部的分区块里。
- 禁止重新引入已删除的命令（如 `just run`）。
- 修改综合或 STA 脚本时，保持命令示例与 `justfile` 一致。
- **Rust 侧是仓库根单一 workspace**：工具 crate 全在 `crates/` 下——`crates/nzea_macro`（跨工具复用的通用 crate：`mods!`/`mod_pub!`/`mod_pub_flat!`/`mod_flat!`）与 `crates/<tool>/<crate>`（工具自己的 crate，目录名去掉工具前缀、包名保留：`crates/probe/cli` = `probe_cli`、`crates/pulse/wave` = `pulse_wave`、`crates/bench/cli` = `bench_cli`）；`members` 列出 `crates/nzea_macro` 与 `crates/nzea/*`、`crates/rtl/*`、`crates/bench/*`、`crates/probe/*`、`crates/pulse/*`；依赖版本集中在根 `[workspace.dependencies]`（各 crate 用 `{ workspace = true }` 引用，含 dev）；cargo 命令在仓库任意子目录下都解析到它。`.zed/settings.json` 的 `linkedProjects` 指向根 `Cargo.toml`：auto-discovery 已被它关掉，新增 crate 放进 `crates/<tool>/` 即可被 LSP 看到，而独立的*新 workspace* 必须再列进 `linkedProjects`。
- **Pulse 组合优先**：分析波形或评估 Pulse 能力时，先读 `.agents/skills/pulse/SKILL.md`，用最小表达式验证已有能力。RTL 特有语义放在模块旁的 `.pulse`，通用组合优先写进标准库。先定位现有表达式、标准库及 JSON 输出无法表达的部分，再考虑扩展求值原语。CLI 负责数据源、执行和输出，避免为每种分析增加命令。
- **事件文件按需添加**：`.pulse` 事件文件遵循“用到再说”原则——调试到某个具体问题、确认事件确实被查询需要时，才为对应模块添加，并**留在该模块的源文件旁**（`crates/rtl/core/src/middle/issue.pulse` 等即此原则的产物，可作示例模板）。禁止提前为未调试模块批量创建事件文件。


## 提交与 Pull Request 指南
优先 `类型: 简洁摘要`（如 `feat: nnu`、`fix: DIV pre path`）。PR 应说明受影响范围、列出验证命令、链接相关问题。修改影响 RTL/时序/调试输出时附报告片段或截图。

### Agent 行为红线（不可违反）

**0. 禁止未经明确允许修改代码。** 任何对源文件的修改（编辑、删除、sed、git 操作）必须在用户明确指令下执行。"推断用户意图"不是授权。当用户说"回滚 difftest 修改"时，你必须先列出所有受影响的文件及其分类，等待确认，不得自行判断哪些该回滚。

**1. 禁止跨仓库推断一致性。** nzea 和 remu 是独立仓库，各自有各自的修改历史和约定。在一个仓库发现签名不匹配时，不得自行修改另一个仓库来"修复一致性"。必须先报告，等待指令。

### Git 操作规范

**Git 写操作需先经用户确认，确认之后可以执行。** 适用于 `commit`、`stash`、`reset`、`checkout`、`cherry-pick`、`revert`、`branch`、`merge`、`rebase`、`push`、`pull` 等。确认必须针对本次具体操作（如“这轮可以提交了”授权当次提交），不得推断为对后续同类操作的长期授权。

读取操作（`log`、`status`、`diff`、`show`、`blame`）属于信息收集，可直接执行，但须始终附加 `--no-pager` 避免阻塞。

### 调试宪法（FPGA/硬件调试规则）
1. **硬件迭代上限**：同一问题硬件测试失败 ≥ 3 次后，**禁止继续硬件迭代**，必须切换到仿真定位。
2. **仿真模型必须官方**：禁止手写 IP 行为模型（如 MIG、MMCM、PLL）。必须使用 Vivado 生成的官方仿真文件。
3. **信号语义必须查文档**：任何 IP 接口信号（mask、极性、对齐方式）不得通过实验反推。优先查 UG/PG 文档，其次查 IP example design 的 RTL 源码。
4. **仿真先行**：修改与外部 IP 交互的逻辑时，先在仿真中验证通过，再上板测试。不长于 5 分钟能跑完的仿真优先于一次 30 分钟的 bitstream 生成。
