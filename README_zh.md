# remu

[English](README.md) | **简体中文**

remu 把 RISC-V 模拟器、调试器、处理器设计和测试程序放在同一个 Rust 工作区里。你可以先用内置的 `remu` 指令集模拟器跑通程序，再切换到 `cosim`，用同一套调试命令检查 RTL 的执行结果。

处理器用 Rust 硬件描述语言 [nzea](crates/nzea/dsl/README.md) 编写。`cosim` 按需调用工作区里的 `rtl_cli`，通过 CIRCT 生成 SystemVerilog，再用 Verilator 编译并加载周期模型。

## 快速开始

安装启用了 `nix-command` 和 `flakes` 的 [Nix](https://nixos.org/download.html)，然后直接克隆 remu，在仓库根目录进入开发环境。

```text
git clone --recurse-submodules https://github.com/CodeWenjiu/REMU.git remu
cd remu
nix develop
```

只用软件模拟器或 Pulse 时，可以改用 `nix develop .#software`。生成 RTL、运行 cosim 或测试整个工作区时用默认的 `nix develop`。已配置 direnv 的用户也可以在根目录执行 `direnv allow`，由 [`.envrc`](.envrc) 加载默认环境。

先用软件模型运行一个裸机程序。成功时会看到 `Hello World` 和 `Answer: 42`。

```nu
just run-app hello_world target=riscv32im --batch
```

再用 RTL 跑 [microbench](crates/app/bins/microbench)，用软件模型做差分测试，并保存运行报告。

```nu
just run-app microbench target=riscv32im backend=cosim difftest=remu app-args=test --batch -- --run-report target/microbench.json
```

首次运行会自动生成并编译模型，无需单独构建 nzea 或先执行 `just dump`。`app-args=test` 使用小规模输入，每项测试都应输出 `PASS`。要在软件模型上运行计分测试，用 `just run-app microbench target=riscv32im app-args=ref --batch`。

## 运行和调试应用

`just run-app` 从 [`crates/app/bins`](crates/app/bins) 选择应用。默认平台是 `--platform remu`，每个应用启动一个 CPU 节点。应用名后面的设置只属于这个节点，直到下一个应用名出现。

| 节点选项 | 用途 |
| --- | --- |
| `target=riscv32im` | 选择应用编译目标和节点 ISA，默认 `riscv32i` |
| `backend=remu` / `backend=cosim` | 选择内置软件模型（默认）或 RTL 周期模型 |
| `difftest=spike` / `difftest=remu` | 启用差分测试并指定参考模型，默认关闭 |
| `app-args=test` | 传给应用的参数，裸机应用在构建时写入 |
| `sim-opt=target=tile` | 向后端传一个选项，不同的键可以分多次指定 |

例如，下面两个节点运行同一个程序，分别通过邮箱发送和接收数据。

```nu
just run-app comm_test app-args=mailbox:tx comm_test app-args=mailbox:rx --batch
```

去掉 `--batch` 即可进入交互调试器。用 `step 5` 单步执行五条指令，`state reg pc read` 查看 PC，`continue` 继续执行。多节点时用 `select 1` 选中第二个节点，`continue all` 启动全部节点，`stop` 停止执行。输入 `help` 查看命令。

`run-app` 的 `--batch` 会自动执行 `continue all`。要自己指定启动命令，把参数放在 `--` 后面。下面的命令执行五条指令，打印 PC 后退出。

```nu
just run-app hello_world -- --batch --startup step 5 and state reg pc read
```

### 选择运行平台

`--platform` 对整次调用生效。下面第一条命令在 remu 进程内用 Spike 做差分，第二条用独立的 `spike` 程序运行应用。

```nu
just run-app hello_world target=riscv32im difftest=spike --batch
just run-app hello_world target=riscv32im --platform spike
```

进程内的 Spike 参考模型从 [Git 子模块](.gitmodules) 按需构建。已有仓库如果没拉取子模块，先执行 `git submodule update --init --recursive`。独立的 `spike` 由 Nix 环境提供。

`--platform host` 在宿主机原生运行，`--platform qemu` 使用 `qemu-system-riscv32`，`--platform rcore` 在 RV64IM 固件和 [rCore 内核](crates/app/rcore/README.md) 上运行用户程序。这三个平台和独立 Spike 每次只运行一个应用。应用需要支持相应平台。

```nu
just run-app hello_world target=riscv64im --platform rcore --batch
```

### 直接加载 ELF

`just build-app` 的第二个位置参数是编译目标。已有 ELF 时可以直接用 `just run` 启动 release 版调试器，或用 `just dev` 启动 debug 版。

```nu
just build-app hello_world riscv32im
just run --node 'elf=target/app/riscv32im-unknown-none-elf/release/app_hello_world,isa=riscv32im,platform=remu' --batch --startup continue all
```

直接调用调试器时，`--node` 内的 `platform=cosim` 对应 `run-app` 的 `backend=cosim`。`--batch` 只执行显式给出的 `--startup` 命令。用 `just run --help` 查看启动参数。

## ISA 与差分测试

[调试器](crates/remu/debugger/src/boot.rs) 接受以下节点 ISA。`isa=` 使用完整的 `riscv` 前缀。[应用构建](crates/app/xtask/src/target.rs) 还受 Rust 编译目标和应用本身的限制，例如模拟器能加载 RV64I ELF，但当前工具链没有 `riscv64i-unknown-none-elf` 目标。

| 节点 ISA | `remu` | `cosim` |
| --- | :---: | :---: |
| `riscv32i`、`riscv32im`、`riscv32imf` | ✓ | ✓ |
| `riscv64i`、`riscv64im` | ✓ | ✓ |
| `riscv32i_zve32x_zvl128b`、`riscv32im_zve32x_zvl128b` | ✓ | — |

一个进程最多有一个 cosim 节点，可以搭配多个软件节点。cosim 和 RV32IMF 开启差分时都只能用 `difftest=remu`。

[差分测试](crates/remu/harness/src/harness.rs)会比较寄存器状态，使用 RV32IMF 时还会核对指令退休记录。遇到内存映射 I/O（MMIO）访问时，参考模型直接从被测节点同步寄存器。因此，`compared_commits` 可能小于 `commits`。

快速开始生成的 `target/microbench.json` 在 `nodes[0]` 下记录了以下指标。

| 字段 | 含义 |
| --- | --- |
| `commits` | 节点已退休的指令数 |
| `compared_commits` | 与参考模型实际比对的指令数 |
| `mmio_syncs` | MMIO 访问触发的寄存器同步次数 |
| `cycles` | RTL 模拟周期数 |
| `simulation_ms` | 宿主机执行仿真所用的毫秒数 |

## 查看 RTL 和波形

cosim 默认运行 `core`。用 `sim-opt=target=tile` 切换到 Tile，或按[外部核接入说明](subjects/README.md) 准备其他设计。`sim-opt=watchdog=3x5` 表示连续三次检查都没有指令退休时停止仿真，每次检查间隔五秒。

模型缓存在 `target/remu-so/cosim/<target>/<isa>/`。日志里的 `generation=hit` 表示复用了生成的设计，`cache=hit` 表示复用了 Verilator 动态库。要单独查看 SystemVerilog、`filelist.f` 和 `resolved-config.json`，可以导出到指定目录。

```nu
just dump --target core --isa riscv32im --flow verilator --out-dir build/inspect-core
```

下面的示例在开发环境中用 Nushell（`nu --no-config-file`）运行。先保存单节点运行记录，再从复位开始回放，只捕获第 1 到 100 个周期的波形。每次录制都需要新目录。

```nu
let run = $'target/hello-(random uuid)'
let wave = $'($run)-wave'
let args = [hello_world target=riscv32im backend=cosim difftest=remu --batch]

just run-app ...$args -- --artifacts $run
just run-app ...$args -- --replay ($run | path join manifest.json) --artifacts $wave --wave-window '1..100'
just pulse-run $wave 1 --scope '*debugger' --signals trace.valid,trace.bits.rd_index,trace.bits.rd_value --json
```

`--wave-window` 按周期编号，`pulse-run` 的第二个参数按指令退休顺序编号，两者都从 1 开始。这里查询第一条指令退休时，时钟上升沿之前的写回信号。要查看已有波形的基本信息，可以运行 `just pulse --wave crates/pulse/cli/tests/reversed.vcd info`。

## 代码与测试

| 目录 | 内容 |
| --- | --- |
| [`crates/remu`](crates/remu) | 交互前端、调试器、差分测试、模拟器、ISA、状态和设备 |
| [`crates/app`](crates/app) | 应用、HAL、共享库、rCore 和构建工具 `xtask` |
| [`crates/nzea`](crates/nzea/dsl/README.md) | 硬件描述语言、CIRCT 绑定、测试和信号元数据 |
| [`crates/rtl`](crates/rtl/README.md) | [处理器核](crates/rtl/core/README.md)、Tile、外设、FPGA 设计和 RTL 生成器 |
| [`crates/pulse`](crates/pulse) · [`crates/bench`](crates/bench) · [`crates/probe`](crates/probe) | 波形分析、性能测量和板级调试 |

模拟器和 RTL 共用[平台地址映射与时序常量](crates/remu/platform)、[统计数据格式](crates/remu/stat)和[设计配置](crates/rtl/config)。单独运行软件模型时，无需加载 CIRCT 或生成硬件。

运行 `just` 查看[全部配方](justfile)。`just test` 测试 nzea、RTL 和相关共享包，`just test xtask` 只测指定的包。完整工作区测试用 `cargo test --workspace --locked`。如果 `build/fp32/` 下还没有 `HardFloat-1.zip`，[浮点测试](crates/rtl/core/src/fp/hardfloat.nu)会从 `www.jhauser.us` 下载它。

## 致谢与许可

remu 的单步调试和状态检查借鉴了 [NEMU](https://github.com/NJU-ProjectN/nemu)。microbench 移植自 [AM kernels](https://github.com/NJU-ProjectN/am-kernels)。各组件和第三方代码的许可请参阅相应目录中的声明。

*本文档由 AI 辅助编写。*
