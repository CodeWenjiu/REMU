# Repository Guidelines

## Project Structure & Module Organization
remu is one Rust workspace (Edition 2024, nightly). Keep crate versions and paths in the root `[workspace.dependencies]`, including build and dev dependencies. Members inherit them with `workspace = true`. Use the single root Cargo.lock, flake and justfile.

- `crates/remu/{tui,debugger,harness,simulator}` contains the UI, commands, differential harness and simulator traits. The simulator backends live in `crates/remu/simulator/{remu,spike,cosim}`. The pinned Spike submodule lives in `crates/remu/simulator/spike/upstream`.
- `crates/remu/{isa,state,types,fmt,logger}` contains ISA types, state, shared types, formatting and logging. `crates/remu/macro` holds declarative macros. `crates/remu/proc_macro` provides the app entry point and the feature-gated nzea syntax.
- `crates/nzea` implements the hardware description language, CIRCT bindings, syntax, trace metadata and test helpers. `crates/rtl` contains hardware designs, the generator CLI and lab tools.
- `crates/remu/platform` holds the default physical map and timing constants. `crates/remu/stat` owns the versioned statistics schema and expressions. `crates/rtl/config` holds policy types and an optional CLI shared by cosim and the generator. Keep these interfaces independent of hardware elaboration and simulator execution.
- `crates/{bench,probe,pulse}` contains benchmark, board and waveform tools. Use one package per directory under its family and keep package prefixes. For example, `crates/probe/cli` is `probe_cli`.
- `crates/app/hal` contains `app_hal` and its platform implementations. `crates/app/xtask` owns app builds and the Cargo runner. `crates/app/rcore` contains the kernel and firmware. Keep applications and private helpers in `crates/app/bins` and move reusable libraries to `crates/app/libs` when they gain a second consumer.
- `subjects/` describes external designs, `synth/` holds synthesis flows and `report/` preserves experiment records. Generated designs belong under `build/` and runtime artifacts under `target/`.

### Hardware and verification

- Keep the reference decoder, execution, CSR and floating-point behavior independent of the DUT. A software-only build must work without CIRCT. Keep `rtl_core` independent of cache, device, tile, simulation and FPGA implementations. Use `nzea_test` only as a dev dependency.
- Keep hardware configuration and validation with the consuming module. Pass clock, cache and simulation options explicitly. Apply defaults at entry points and keep resource limits in the CLI. Follow [the RTL conventions](crates/rtl/README.md) for validation, typed ports, bundles and whole-protocol connections.
- Keep Pulse waveform operations generic. Opt into design metadata with `--trace`. Start with existing expressions and add design-specific events beside their RTL module as needed.
- Use official Vivado IP models and verify IP signal semantics against vendor documentation or example designs. Simulate IP interactions before board tests. After three unsuccessful hardware trials for the same issue, debug in simulation.

### Scripting Constitution (MUST follow)

- **Nushell is the only scripting language for repository-owned automation.** Use `.nu` for scripts, including build/run helpers, tests and data processing. Use Nushell syntax for `just` recipes and generated programs (including `xtask print`). Do not add Shell or Python scripts, inline snippets, or wrappers that delegate to `sh -c`, `bash -c` or `python -c`.
- Run scripts with `nu --no-config-file` from the Nix dev shell. Forward arguments as lists, preserve failures and keep implementation next to its owning feature. For a single external program in Rust, prefer `std::process::Command` with separate arguments over an interpreter.
- Leave vendored code and submodules upstream-owned. Where a host mandates its own syntax (e.g. direnv or Nix environment hooks), keep only the required integration there; put procedural automation in Nushell.

### Build Script Rules (MUST follow)

1. **Cross-crate logic goes through `[build-dependencies]`.** When a library crate (e.g. `remu_simulator_cosim`) owns linker flags or build logic that the final binary (e.g. `cli`) must emit, the library exposes a **normal Rust function** (not a build.rs side-effect), and `cli` depends on it via `[build-dependencies]` and calls it. Never try to smuggle data through `cargo:rustc-link-arg` from a library's build.rs.

2. **`cargo:rustc-link-arg` from a library crate's build.rs only applies to that library's compilation, never to the final binary.** Linker flags for the binary MUST come from the binary crate's own build.rs (or a function called from it).

### Module Declaration Constitution (MUST follow)

Every crate MUST declare its modules through `remu_macro` macros. **Bare `mod` / `pub mod` for file-based module plumbing is forbidden** — the macros are the single source of truth for how modules are wired into the crate.

#### The two macros

| Macro | Usage | Expands to |
|-------|-------|------------|
| `mod_prv!(X, Y);` | Crate-private modules | `mod X; mod Y;` |
| `mod_pub!(X, Y);` | Public sub-modules | `pub mod X; pub mod Y;` |
| `mod_pub!(crate, X, Y);` | Crate-visible modules | `pub(crate) mod X; pub(crate) mod Y;` |
| `mod_pub!(super, X, Y);` | Parent-visible modules | `pub(super) mod X; pub(super) mod Y;` |

```rust
// ✅ CORRECT
remu_macro::mod_prv!(error, compound_command);
remu_macro::mod_pub!(reg, bus);
remu_macro::mod_pub!(crate, flow);
remu_macro::mod_pub!(super, helpers);

// Explicit re-exports (AFTER macros):
pub use wordlen::{Xlen, MachineWord};
pub use flow::command::{Command, DebuggerCommand};

// ❌ WRONG
mod internal;            // bare mod without macro
pub use internal::*;     // wildcard re-export
```

**Rationale**: The macro communicates intent ("private implementation" vs "public API"). Visibility is controlled at the module level with Rust's native `pub` / `pub(crate)` / `pub(super)` keywords. Explicit `pub use` lines make the crate's public API auditable — every exported symbol is visible in lib.rs.

> See `.agents/skills/module-setup/` for step-by-step workflows and common mistakes.

#### Visibility principle (MUST follow)

1. **Module is the minimum unit of visibility control.** Prefer `mod_pub!(crate, X)` over individually re-exporting symbols from `X`. If most of a module's `pub` items are re-exported at the parent level, the module itself should be visible at that level.

2. **Minimize symbol scope.** Use the most restrictive visibility possible:
   - `pub` only for true public API (used by external crates)
   - `pub(crate)` for crate-internal sharing
   - `pub(super)` for parent-module-only sharing
   - Default (private) otherwise

3. **No wildcard re-exports.** `pub use X::*;` is forbidden — it defeats the purpose of explicit visibility control and causes unnecessary recompilation cascades.

**Single-call-per-type rule**: Each macro MUST appear at most once per file. Merge all same-type modules into one call.

**Inline modules are exempt**: `mod tests { ... }` and similar inline blocks are not subject to these rules.

**`as` alias exception**: Manual `pub use LongName as Short;` is allowed after macros for aliasing.

**`#[macro_export]` macro rules**: A macro annotated with `#[macro_export]` MUST be defined and consumed in the same Rust source file. External crates import normally via `use crate_name::macro_name;`.

**`prelude` module convention**: Declare with `mod_pub!(prelude);`. Use explicit `pub use crate::module::Item;` inside (never `pub use *;`). External crates import via `use remu_xxx::prelude::*;`.

**Exception — `remu_macro` bootstrap**: Uses bare `mod module; mod require;` because the macros are defined inside those modules. This is the only crate allowed to use bare `mod`.

### Data-Flow File Conventions (SHOULD follow)

When a crate needs to define its own runtime initialization, compile-time generics, or operation commands, group them in a `src/flow/` subdirectory:

```
src/flow/
  mod.rs         → remu_macro::mod_prv!(command, option, generic);
  command.rs     → Runtime operation commands
  option.rs      → Runtime initialization config
  generic.rs     → Compile-time generic type configuration
```

The parent `lib.rs` declares it with `remu_macro::mod_pub!(crate, flow);`.

Rules:
- Create only the files needed. Skip `generic.rs` or `command.rs` if not applicable.
- The pattern recurses downward: `src/flow/`, `src/bus/flow/`, `src/reg/flow/`.
- `generic.rs` replaces the old `policy.rs` naming.

> See `.agents/skills/flow-files/` for templates and detailed conventions.

## Design Decisions & Patterns (SHOULD understand)

This section records smaller architectural choices that guide day-to-day implementation. Unlike the Module Declaration Constitution, these are not enforced by macros — they are conventions to follow when writing new code.

### Minimal diffs

The smaller the change, the better: touch only what the task needs. No drive-by reformatting, renaming or restructuring, no unrequested abstractions, types or options. Prefer the smallest fix that solves the problem; leave unrelated issues for a separate change.

### Comment philosophy

Write almost no comments. Business logic is explained by the code itself, not by prose. A `//` comment is warranted only for a genuinely complex generic or an `unsafe` block (`// Safety:` justification); a doc comment only where the contract is not evident from the signature. The why of a change belongs in the commit message, not in the code.

### Performance-first architecture

`State` lives under `Simulator`, not `Debugger`. The performance bottleneck is instruction execution, so State must be owned by the simulator to enable unchecked memory access, aggressive inlining, and zero-cost generics on the hot path.

### Tracer frontend/backend decoupling

The CLI defines a concrete `Tracer` trait implementation (the "frontend" — how data is displayed). The simulator and harness layers only see a `TracerDyn` ( `Rc<RefCell<dyn Tracer>>` ) and call it when they have information to output. The frontend decides display format; the backend decides what and when to emit.

### Error handling: detect-and-consume (MUST follow)

When an error is detected deep in the call stack and the correct response is to print diagnostic information to the user, the detailed error data MUST be **consumed at the point of printing** and not propagated upward in full.

- **Detection layer** (harness / simulator): Print the detailed diagnostic (e.g., difftest mismatch register dump), then return a bare, data-free error variant upward.
- **Intermediate layers**: Pass the error up without re-printing.
- **Entry layer** (CLI / `main`): Add context to stderr (e.g., `"startup execution error: ..."`) but when converting to `anyhow::Error`, carry only the fact of failure (e.g., `"startup failed"`).

This prevents error details from being printed twice — once by the layer that detected the error and again by the layer that reports the failure. The principle is: **where an error is printed, it is consumed** (哪里处理哪里消耗).

## Build, Test, and Development Commands

**All commands MUST run inside the Nix dev shell** (`nix develop` or via `direnv allow`). The flake provides required toolchains (Rust nightly, mold, verilator, clang, cmake, etc.) and library paths (zlib, openssl) that the linker needs. Never run `cargo` directly outside the shell.

Use `nix develop .#software` for the software simulator and generic waveform tools. Use the default shell for RTL, cosim and full workspace tests. Keep shell entry outside recipes.

- `just dump --target core --isa riscv32im --flow verilator` generates RTL with the local `rtl_cli`.
- `just test` runs the RTL suites. `just test rtl_core` selects a package.
- `just compare-core --isa riscv32imc --profiles baseline,bimodal --skip-sta` checks compressed hardware control workloads.
- `just run-app microbench target=riscv32im backend=cosim difftest=remu app-args=test --batch` runs the generated core with the independent software reference.

- `just build`: build `remu_tui` in debug mode.
- `just dev -- <args>`: run debug CLI with backtraces.
- `just run -- <args>`: run release CLI with backtraces.
- `just build-app <app> [target]`: build embedded app via `xtask`.
- `just run-app <app> [target=...]...`: build one app per CPU and run them under the selected platform/ISA target.
- `just clean-app` / `just clean-all`: remove app artifacts / full workspace artifacts.

Direct Cargo examples: `cargo test --workspace`, `cargo run -p remu_tui --release -- --help`.

## Coding Style & Naming Conventions
- Follow Rust defaults: 4-space indentation, `snake_case` for functions/modules, `PascalCase` for types/traits, `SCREAMING_SNAKE_CASE` for constants.
- Keep crates and modules focused by layer (CLI, simulator, state, HAL).
- Prefer `cargo fmt --all` and `cargo clippy --workspace --all-targets` before submitting.
- Workspace lints are enabled via `lints.workspace = true`; treat warnings as actionable.

## Testing Guidelines
- Primary test command: `cargo test --workspace`.
- Unit tests are in-module (`#[test]`), e.g. in `crates/app/xtask` and parser-related crates.
- Add tests with each behavior change, especially ISA parsing/target resolution and simulator correctness paths.
- No repository-wide coverage threshold is currently enforced; prioritize meaningful execution-path coverage.

## Commit & Pull Request Guidelines
- Recent history follows Conventional-Commit-like prefixes: `feat:`, `fix:`, `refactor:`, `docs:`, `chore:`, and scoped forms like `feat(app): ...`.
- Keep commits small and single-purpose; use imperative summaries.
- PRs should include: problem statement, key changes, validation commands run, and related issue links.
- For CLI/output changes, include example commands and representative output snippets.
