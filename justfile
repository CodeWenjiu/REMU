set positional-arguments

_default:
    @just --list

dev *args:
    @RUST_BACKTRACE=1 cargo run -p remu_tui -- {{ args }}

build:
    @cargo build -p remu_tui

run *args:
    @RUST_BACKTRACE=1 cargo run -p remu_tui --release -- {{ args }}

clean-all:
    @cargo clean

build-app APP target="riscv32i":
    @script="$(cargo run -p xtask -- print build-app "{{ APP }}" "{{ target }}")" && eval "$script"

clean-app:
    @rm -rf "{{ justfile_directory() }}/target/app" "{{ justfile_directory() }}/target/app_zve32x"

# APP [key=value]...; keys: target backend difftest app-args sim-opt; flags: --platform --dev --batch
run-app *args:
    @script="$(cargo run -p xtask -- print run-app "$@")" && eval "$script"
