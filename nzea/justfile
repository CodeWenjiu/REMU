_default:
    @just --list

# 准备 Rust 工作区依赖并检查 RTL 生成器。
init:
    @cargo fetch --locked
    @cargo check --locked -j 2 -p rtl_cli

# 模拟器调用的是 `just dump --target core --isa riscv32im [--outDir <dir>]`，所以 flag 直接透传给 CLI（默认值在那边）；
# 不给 --outDir 时布局是 build/<target>/<platform>/<isa> —— 板级则是 build/fpga/<board>/<isa>，
# 即 Vivado 工作根所在的目录。`--target` 选层：core / tile / fpga，另有 `subject` 只生成外部对象要摆的边界 RTL。

# 用 Rust 和 CIRCT 生成 Verilog。
[group('build')]
[positional-arguments]
dump *ARGS:
    @cargo run --locked --quiet -j 2 -p rtl_cli -- --workspace-layout "$@"

# 用同一个生成器输出到隔离的 build/rust 树。
[group('build')]
[positional-arguments]
dump-rust *ARGS:
    @cargo run --locked --quiet -j 2 -p rtl_cli -- "$@"


# 用 Rust 生成外部核的总线与计时边界并装配设计。
[group('build')]
subject-rust name:
    @just dump-rust --target subject
    @nu -n subjects/assemble.nu {{ quote(name) }} build/rust/subject-rtl build/rust/subject/{{ quote(name) }}

# 把 subjects/<name> 整理成一个自包含目录。
[group('build')]
subject name:
    @just dump --target subject --outDir build/subject-rtl
    @nu -n subjects/assemble.nu {{ quote(name) }} build/subject-rtl build/subject/{{ quote(name) }}

# 编译并放映周报：默认当天，也可给日期或 .typ 路径。
[group('report')]
report target='':
    @nu -n report/present.nu {{ quote(target) }}

# 三段一条链：生成综合用顶层（`--flow yosys`，总线外露、无 DPI bridge）、Yosys 综合（设置 PDK_PATH 时映
# 射到 PDK）、STA。需要 PDK_PATH 与 iEDA；面积写在 synth_stat.txt，时序在 *.rpt。

# 综合并对网表跑 STA。
[group('build')]
sta *ARGS:
    @just dump --flow yosys {{ ARGS }}
    @nu synth/flow/synth.nu {{ ARGS }}
    @nu synth/flow/sta.nu {{ ARGS }}

# 对比同一 ISA 下多个 Core 配置的控制负载、综合面积和布局前时序。
[group('build')]
[positional-arguments]
compare-core *ARGS:
    @nu -n synth/flow/compare-profiles.nu --control "$@"

# 综合 Rust 生成的核心或 Tile 并对网表跑 STA。
[group('build')]
sta-rust target='core' isa='riscv32i':
    @just dump-rust --target {{ quote(target) }} --isa {{ quote(isa) }} --flow yosys
    @nu synth/flow/synth.nu --target {{ quote(target) }} --isa {{ quote(isa) }} build/rust/{{ quote(isa) }}/{{ quote(target) }}
    @nu synth/flow/sta.nu --target {{ quote(target) }} --isa {{ quote(isa) }} build/rust/{{ quote(isa) }}/{{ quote(target) }}/synth

# 首次运行下载并校验 Berkeley HardFloat 和 SoftFloat，缓存于 build/fp32/。

# 对照 SoftFloat 验证独立 FP32 运算单元并综合测时序。
[group('test')]
test-fp32:
    @nu -n crates/rtl/core/tests/fp32/check.nu

# 比较 RV32IM 与 RV32IMF 的短控制段输出和逐步周期数。
[group('test')]
test-control:
    @nu -n crates/rtl/core/tests/control/check.nu

# 逐拍核对发射级的 Pulse 事件与 RTL 计数器。
[group('test')]
test-issue-events:
    @just dump --target core --isa riscv32imf --flow verilator --keep-ports --outDir build/issue-events/rtl
    @nu -n crates/rtl/core/tests/issue/check.nu build/issue-events/rtl

# 验证 RV32IMF 的寄存器、浮点状态、异常和逐条退休记录。
[group('test')]
test-fp-retire:
    @just dump --target tile --isa riscv32imf --flow yosys --keep-ports --tcm true --icache none --dcache none --outDir build/tcm/fp
    @nu -n crates/rtl/tile/tests/fp_retire.nu
    @nu -n crates/rtl/tile/tests/fp_retire.nu --irq-at-fdiv

# 验证 Tile 本地存储并测量短程序的步长与中断响应。
[group('test')]
test-tcm:
    @nu -n crates/rtl/tile/tests/tcm.nu

# 测量机械臂单帧的 I²C 读写与定时中断延迟。
[group('test')]
test-arm-io:
    @nu -n crates/rtl/tile/tests/arm_io.nu

# 跑 Rust RTL 生成器、模块仿真和 DSL 测试。
[group('test')]
test-rust:
    @cargo test --offline --locked -j 2 -p nzea -p nzea_circt -p nzea_test -p rtl_common -p rtl_platform -p rtl_device -p rtl_cache -p rtl_core -p rtl_tile -p rtl_sim -p rtl_fpga -p rtl_lab -p rtl_cli -- --test-threads=2

# 用 Rust 核对照 RV32IM 和 RV32IMF 控制程序的数值和退休记录。
[group('test')]
test-rust-control:
    @nu -n crates/rtl/core/tests/control/check.nu --rust


# 逐拍核对 Rust 发射级的 Pulse 事件和计数器。
[group('test')]
test-rust-issue-events:
    @just dump-rust --target core --isa riscv32imf --flow verilator --keep-ports --out-dir build/rust/issue-events/rtl
    @CARGO_NET_OFFLINE=true nu -n crates/rtl/core/tests/issue/check.nu build/rust/issue-events/rtl

# 在 Rust Tile 上跑 TCM、机械臂和浮点退休定向测试。
[group('test')]
test-rust-tile:
    @nu -n crates/rtl/tile/tests/tcm.nu --rust
    @nu -n crates/rtl/tile/tests/arm_io.nu --rust
    @just dump-rust --target tile --isa riscv32imf --flow yosys --keep-ports --tcm true --icache none --dcache none --out-dir build/rust/tcm/fp
    @nu -n crates/rtl/tile/tests/fp_retire.nu build/rust/tcm/fp --irq-at-fdiv

# 跑全部 RTL 测试或指定的 Rust 包。
[group('test')]
test module='':
    @{{ if module == '' { 'just test-rust' } else { 'cargo test --locked -j 2 -p ' + quote(module) + ' -- --test-threads=2' } }}

# 构造器是 `crates/rtl/core/tests/asm/build-elf.nu`，程序是 `crates/rtl/core/tests/asm/<name>.S`；运行属于 remu 自己的
# shell —— 运行命令写在程序头部。

# 把 difftest 程序汇编成 `build/asm/` 下的 ELF。
[group('test')]
asm-elf name target='riscv32im':
    @nu -n crates/rtl/core/tests/asm/build-elf.nu {{ quote(name) }} {{ quote(target) }}

# 跑指定 Rust 包中名称匹配的测试。
[group('test')]
test-match module pattern:
    @cargo test --locked -j 2 -p {{ quote(module) }} -- {{ quote(pattern) }} --test-threads=2

# 列出、描述、生成或导出实验模块。
[group('lab')]
[positional-arguments]
lab *ARGS:
    @cargo run --locked --quiet -j 2 -p rtl_lab -- "$@"


# 删除 build 树。
[group('utility')]
clean:
    @rm -rf build

# 删除 build 树与 Cargo 构建产物。
[group('utility')]
clean-all: clean
    @cargo clean

# 用 surfer 打开波形。
[group('utility')]
wave path:
    @nixGLIntel surfer {{ path }}

# ---- FPGA (lxb_artix7 / Vivado) ----
# 板级流程住在自己的模块里，和实现它的脚本放在一起（用 `just --list fpga` 列出）。
# RTL 走本表的 `just dump --target fpga`，模块从那份 dump 树出发。

# 板子的 Vivado 工程、比特流与 ILA 抓取。
mod fpga 'crates/rtl/fpga/justfile'

# ---- board tools (crates/probe/) ----
# 工具箱只和已编程的板子打交道，不依赖核心源码。两个 recipe 都是纯透传：
# 子命令与它们的默认值住在工具自己的 `--help` 里，这里不再存第二份。

# 和已编程的板子通信。
[group('probe')]
probe *ARGS:
    @cargo run --release --quiet -p probe_cli -- {{ ARGS }}

# 内建程序用 `--list` 列出（`just asm2hex --list`）。

# 把测试程序汇编成 tile boot hex。
[group('probe')]
asm2hex *ARGS:
    @cargo run --release --quiet -p asm2hex -- {{ ARGS }}
