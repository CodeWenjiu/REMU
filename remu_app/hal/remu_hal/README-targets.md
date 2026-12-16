# RISC-V targets

HAL overview: [README.md](README.md) · [README_zh.md](README_zh.md)

Built-in triples: `riscv32i-unknown-none-elf`, `riscv32im-unknown-none-elf`, `riscv32imac-unknown-none-elf`.

## Named extension shorthands (xtask, winnow)

Multi-segment ISA strings (anything that is **not** a single standard RISC-V letter in the triple) are parsed in **`remu_app/hal/xtask/src/isa_shorthand.rs`**: base `riscv32i` / `riscv32im` / `riscv32imac`, then zero or more `_`-separated **named** segments. Each segment is registered there (longest match first in the parser). The resolved **`CargoTarget`** is checked against **`remu_types::isa::IsaSpec`** so `REMU_ISA` / `--isa` stays consistent with the rest of the workspace.

Adding another named extension: extend **`NamedExtension`**, **`named_extension_segment`**, and the match in **`CargoTarget::try_from_parsed`** (and add **`ExtensionSpec`** in `remu_types` if the simulator should understand it).

### Zve shorthand (`riscv32im_zve32x_zvl128b`, `riscv32i_zve32x_zvl128b`)

Handled entirely in **xtask** (no Zve JSON in-tree):

- **`--target`** is the base triple (`riscv32im-unknown-none-elf` or `riscv32i-unknown-none-elf`).
- **`CARGO_TARGET_RISCV32IM_UNKNOWN_NONE_ELF_RUSTFLAGS`** or **`CARGO_TARGET_RISCV32I_UNKNOWN_NONE_ELF_RUSTFLAGS`** is set to **`-C target-feature=+zve32x,+zvl128b`** (merged with any existing value for that env var).
- The run command passes **`--isa riscv32im_zve32x_zvl128b`** explicitly (the cargo `--target` is still the base triple).
- **`CARGO_TARGET_DIR`** uses **`target/app_zve32x`** instead of **`target/app`** so Zve and plain RV32IM builds do not overwrite each other.

Optional **`remu_app/hal/remu_hal/<name>.json`** targets still work; printed commands add **`-Z json-target-spec`**.

### `xtask print` (Nushell, from the workspace root)

`run-app` and `build-app` print a Nushell program to stdout. Pass it to `--commands` so the program keeps the terminal available for interactive input.

```nu
nu --no-config-file --commands (cargo run -p xtask -- print run-app hello_world target=riscv32im_zve32x_zvl128b | str trim)
nu --no-config-file --commands (cargo run -p xtask -- print build-app hello_world riscv32im_zve32x_zvl128b | str trim)
```

`just build-app` / `just run-app` wrap the above. `clean-app` removes `target/app` and `target/app_zve32x`.

### App ISA restrictions (`[package.metadata.remu]`)

Apps may **opt in** to a restricted target list by adding a `package.metadata.remu` section to their `Cargo.toml`:

```toml
[package.metadata.remu]
isas = ["riscv32im", "riscv32im_zve32x_zvl128b", "host"]
```

Entries use the same vocabulary as xtask target arguments (`riscv32i` / `riscv32im` / `riscv32imac` / `riscv64*`, plus `_zve32x_zvl128b` suffix when needed) and the special token `host`. Apps **without** the section keep supporting every target.

When the requested target is not in the list, `xtask print run-app` / `build-app` (and therefore `just run-app` / `just build-app`) fail **before** invoking cargo with a message listing the supported targets. `xtask print check-app <name> <target>` is a validation-only variant used by the host branch of `just run-app`.

[`remu-cargo-runner.nu`](scripts/remu-cargo-runner.nu) **unsets `CARGO_TARGET_DIR`** before running host `xtask` and `remu_tui`: otherwise that variable leaks from embedded `cargo run` and host artifacts would live under `target/app*`, so `clean-app` would delete them and force a full `remu_tui` rebuild.

### Manual Zve (no xtask)

```nu
with-env {
    REMU_ISA: 'riscv32im_zve32x_zvl128b'
    CARGO_TARGET_RISCV32IM_UNKNOWN_NONE_ELF_RUSTFLAGS: '-C link-arg=-Tmemory.x -C link-arg=-Tlink/tohost.x --cfg platform_remu -C target-feature=+zve32x,+zvl128b'
    CARGO_TARGET_DIR: 'target/app_zve32x'  # optional; avoids clobbering target/app
} {
    cargo run -p remu_app_hello_world --target riscv32im-unknown-none-elf --release -Z build-std=core,alloc
}
```

Use **`-Z build-std=core,alloc`** for these apps.
