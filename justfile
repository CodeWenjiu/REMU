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

clean-all:
    @cargo clean

[script]
build-app APP target="riscv32i":
    def main [app: string, target: string] {
        let script = (^cargo run -p xtask -- print build-app $app $target)
        exec nu --no-config-file --commands $script
    }

clean-app:
    @rm -rf target/app target/app_zve32x target/app_rv32imf

# APP [key=value]...; keys: target backend difftest app-args sim-opt; flags: --platform --dev --batch
[script]
run-app *args:
    source "{{justfile_directory()}}/remu_app/hal/xtask/src/commands/run_app_cache/bootstrap.nu"
