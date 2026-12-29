---
name: new-crate
description: Add a library, tool, simulator backend or application to remu's single Cargo workspace.
---

# Add a crate

## Choose a directory

| Role | Directory |
|---|---|
| Simulator, debugger or shared remu library | `crates/remu/<name>/` |
| Simulator backend | `crates/remu/simulator/simulators/<name>/` |
| Hardware language or generation support | `crates/nzea/<name>/` |
| Hardware design or RTL tool | `crates/rtl/<name>/` |
| Waveform, board or benchmark tool | `crates/{pulse,probe,bench}/<name>/` |
| Shared declarative macros | `crates/macro/` |
| Shared procedural macros | `crates/proc_macro/` |
| Runnable application | `remu_app/bins/<name>/` |
| Shared platform facility | `remu_app/hal/<crate>/` |
| Reusable application library | `remu_app/libs/<crate>/` |
| Private helper or code generator | Inside the owning app |

Use the package family's prefix in the package name and omit it from the directory under `crates/`. For example, `crates/remu/example` has package name `remu_example`. Product-independent application libraries use their own names.

## Add the manifest

Use the root `Cargo.toml` and `Cargo.lock`. Check the existing workspace member globs before adding an explicit entry. Containers such as `remu_app/bins/nes` belong in `exclude`. Register their member crates and nested private helpers explicitly.

```toml
[package]
name = "remu_example"
version = "0.1.0"
edition = "2024"

[dependencies]
remu_macro.workspace = true

[lints]
workspace = true
```

Declare dependency versions and local paths in the root `[workspace.dependencies]`. Choose current stable versions when adding dependencies. In member manifests, inherit dependencies with `workspace = true`, including build and development dependencies. Enable features only where needed. Register a local library in the root dependency table for its consumers.

Pick `src/lib.rs` or `src/main.rs` according to the crate's role. Add `remu_macro` when declaring modules or using shared validation macros. Follow the [module declarations](../module-setup/SKILL.md) and [flow conventions](../flow-files/SKILL.md). Keep linker arguments for a final binary in its own build script. For runtime-built simulator libraries see [lazy native libraries](../lazy-native-so/SKILL.md).

## Verify

Run from the root Nix shell. Update the root lockfile for the new member, review its diff, then run the package's tests. Bare-metal packages also need their app-specific target build.

```nu
cargo check -p remu_example
cargo test --locked -p remu_example
```
