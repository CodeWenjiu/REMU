set positional-arguments
set shell := ["nu", "--no-config-file", "--commands"]
set script-interpreter := ["nu", "--no-config-file"]

_default:
    @just --list

[script]
dev *args:
    def --wrapped main [...args] {
        $env.RUST_BACKTRACE = '1'
        exec cargo run -p remu_tui -- ...$args
    }

build:
    @cargo build -p remu_tui

[script]
run *args:
    def --wrapped main [...args] {
        $env.RUST_BACKTRACE = '1'
        exec cargo run -p remu_tui --release -- ...$args
    }

clean-all: clean
    @cargo clean

[script]
build-app APP target="riscv32i" *args:
    def --wrapped main [app: string, target: string, ...args] {
        let script = (^cargo run -p xtask -- print build-app $app $target ...$args)
        exec nu --no-config-file --commands $script
    }

clean-app:
    @rm -rf target/app target/app_zve32x target/app_rv32imf

# APP [key=value]...; keys: target backend difftest app-args sim-opt; flags: --platform --dev --batch
[script]
run-app *args:
    source "{{justfile_directory()}}/crates/app/xtask/src/commands/run_app_cache/bootstrap.nu"

# 准备工作区依赖并检查 RTL 生成器。
[group('build')]
init:
    @cargo fetch --locked
    @cargo check --locked -j 2 -p rtl_cli

# 生成 Verilog，默认按目标、平台和 ISA 存入 build/。
[group('build')]
[script]
dump *args:
    def --wrapped main [...args] {
        exec cargo run --locked --quiet -j 2 -p rtl_cli -- ...$args
    }

# 生成外部核的总线与计时边界并装配设计。
[group('build')]
[script]
subject name:
    def main [name: string] {
        ^just dump --target subject
        exec nu --no-config-file subjects/assemble.nu $name build/subject-rtl (['build/subject' $name] | path join)
    }

# 编译并放映周报，默认当天，也可传入日期或 .typ 路径。
[group('report')]
[script]
report target='':
    def main [target: string] {
        exec nu --no-config-file report/present.nu $target
    }

# 综合并对网表跑 STA。
[group('build')]
[script]
sta *args:
    def --wrapped main [--target: string = 'core', --isa: string = 'riscv32i', --platform: string = 'yosys', --out-dir: path, ...args] {
        let dir = $out_dir | default (['build' $target $platform $isa] | path join)
        let design = [--target $target --isa $isa --platform $platform]
        ^just dump --flow yosys ...$design --out-dir $dir ...$args
        ^nu --no-config-file synth/flow/synth.nu ...$design $dir
        exec nu --no-config-file synth/flow/sta.nu ...$design ($dir | path join synth)
    }

# 对比同一 ISA 下多个 Core 配置的控制负载、综合面积和布局前时序。
[group('build')]
[script]
compare-core *args:
    def --wrapped main [...args] {
        exec nu --no-config-file synth/flow/compare-profiles.nu --control ...$args
    }

# 对照 SoftFloat 验证独立 FP32 运算单元并综合测时序。
[group('test')]
test-fp32:
    @nu --no-config-file crates/rtl/core/tests/fp32/check.nu

# 比较 RV32IM 与 RV32IMF 的短控制段输出和逐步周期数。
[group('test')]
[script]
test-control *args:
    def --wrapped main [...args] {
        exec nu --no-config-file crates/rtl/core/tests/control/check.nu ...$args
    }

# 逐拍核对发射级的 Pulse 事件与 RTL 计数器。
[group('test')]
test-issue-events:
    @just dump --target core --isa riscv32imf --flow verilator --keep-ports --out-dir build/issue-events/rtl
    @nu --no-config-file crates/rtl/core/tests/issue/check.nu build/issue-events/rtl

# 验证 RV32IMF 的寄存器、浮点状态、异常和逐条退休记录。
[group('test')]
test-fp-retire:
    @just dump --target tile --isa riscv32imf --flow yosys --keep-ports --tcm true --icache none --dcache none --out-dir build/tcm/fp
    @nu --no-config-file crates/rtl/tile/tests/fp_retire.nu
    @nu --no-config-file crates/rtl/tile/tests/fp_retire.nu --irq-at-fdiv

# 验证 Tile 本地存储并测量短程序的步长与中断响应。
[group('test')]
test-tcm:
    @nu --no-config-file crates/rtl/tile/tests/tcm.nu

# 测量机械臂单帧的 I²C 读写与定时中断延迟。
[group('test')]
test-arm-io:
    @nu --no-config-file crates/rtl/tile/tests/arm_io.nu

# 验证 Tile 本地存储、机械臂 I/O 和浮点退休。
[group('test')]
test-tile: test-tcm test-arm-io test-fp-retire

# 跑全部 RTL 测试或指定的 Rust 包。
[group('test')]
[script]
test module='':
    def main [module: string] {
        let packages = if $module == '' {
            [nzea nzea_circt nzea_test remu_platform remu_stat rtl_config rtl_common rtl_platform rtl_device rtl_cache rtl_core rtl_tile rtl_sim rtl_fpga rtl_lab rtl_cli]
        } else { [$module] }
        let flags = $packages | each {|pkg| [-p $pkg] } | flatten
        exec cargo test --locked -j 2 ...$flags -- --test-threads=2
    }

# 把 difftest 程序汇编成 build/asm/ 下的 ELF。
[group('test')]
[script]
asm-elf name target='riscv32im':
    def main [name: string, target: string] {
        exec nu --no-config-file crates/rtl/core/tests/asm/build-elf.nu $name $target
    }

# 跑指定 Rust 包中名称匹配的测试。
[group('test')]
[script]
test-match module pattern:
    def main [module: string, pattern: string] {
        exec cargo test --locked -j 2 -p $module -- $pattern --test-threads=2
    }

# 列出、描述、生成或导出实验模块。
[group('lab')]
[script]
lab *args:
    def --wrapped main [...args] {
        exec cargo run --locked --quiet -j 2 -p rtl_lab -- ...$args
    }

# 删除 RTL 构建树。
[group('utility')]
clean:
    @rm -rf build

# 用 surfer 打开波形。
[group('utility')]
[script]
wave path:
    def main [path: string] {
        exec nixGLIntel surfer $path
    }

# 板子的 Vivado 工程、比特流与 ILA 抓取。
mod fpga 'crates/rtl/fpga/justfile'

# 和已编程的板子通信。
[group('probe')]
[script]
probe *args:
    def --wrapped main [...args] {
        exec cargo run --locked --release --quiet -p probe_cli -- ...$args
    }

# 把测试程序汇编成 tile boot hex。
[group('probe')]
[script]
asm2hex *args:
    def --wrapped main [...args] {
        exec cargo run --locked --release --quiet -p asm2hex -- ...$args
    }

# 用 Pulse 分析波形。
[group('utility')]
[script]
pulse *args:
    def --wrapped main [...args] {
        exec cargo run --locked --profile pulse-release --quiet -p pulse_cli -- ...$args
    }

# 按运行目录或 manifest.json 和退休序号查询波形。
[group('utility')]
[script]
pulse-run *args:
    source "{{justfile_directory()}}/crates/remu/debugger/pulse-run.nu"
