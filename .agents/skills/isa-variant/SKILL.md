---
name: isa-variant
description: Add a new ISA variant or extension to remu. Covers Isa<W, M, V, F> aliases, V<VLENB, CSR> configs, IsaSpec parsing, backend support matrices, and boot dispatch.
---

## Design (read first)

- `Isa<W: Xlen, const M: bool = false, V: VConfig = NoV, F: FpState = ()>` in
  `crates/remu/isa/src/isa/isa.rs` is the type-level ISA tag. `W` is the machine word,
  `M` is the M-extension bit, `V` is the vector layout and `F` selects the floating-point register state.
- `IsaDef` in `crates/remu/isa/src/isa/mod.rs` is the projection trait used by generic
  code (`I::XLEN`, `I::VConfig`, `I::HAS_M`, ...). It is implemented once, by a
  blanket impl for `Isa<W, M, V, F>`; there are no marker structs and no per-ISA
  `impl IsaDef`.
- `V<const VLENB: usize, S: VectorCsrState = ()>` in `crates/remu/isa/src/isa/v.rs`
  is the vector config: `VLENB` bytes per register, `S` the CSR state layout.
  `NoV = V<0>` (zero-sized vector state), `Zve32xZvl128b = V<16, VectorCsrFields>`.
- `misa`, `HAS_M`, and both ISA strings are computed by `Isa` const methods, not
  duplicated per alias. `ISA_STR` is the canonical `riscv*` spelling; `SPIKE_ISA_STR`
  is Spike's `rv*` spelling.
- Backend support is **not** in the ISA table: each backend owns its matrix
  (`RemuIsaKind`, `CosimIsaKind`).

## Adding a variant from existing axes

Example: `RV64IM_zve32x_zvl128b`.

1. Add the alias in `crates/remu/isa/src/isa/isa.rs`:

   ```rust
   pub type RV64IM_zve32x_zvl128b = Isa<u64, true, Zve32xZvl128b>;
   ```

2. Re-export it from `crates/remu/isa/src/isa/mod.rs`:

   ```rust
   pub use isa::{..., RV64IM_zve32x_zvl128b};
   ```

3. Make it parseable. Add an `IsaBase` or `ExtensionSpec` variant only if the
   new spelling is not already covered:

   - `IsaBase`: `Rv32I`, `Rv32Im`, `Rv32Imf`, `Rv64I`, `Rv64Im` (base prefix, before `_`)
   - `ExtensionSpec`: `None`, `Zve32xZvl128b` (suffix after `_`)

   Update the corresponding `FromStr` match in `crates/remu/isa/src/isa/mod.rs`.
   `IsaSpec::from_str` accepts both `riscv64im` and
   `riscv64im-unknown-none-elf`.

4. Update `Isa` const methods if the combination is new:

   - `Isa::misa()` — XLEN, M and F bits; add a new bit only for a new extension.
   - `Isa::strings()` handles `F::ENABLED` separately, then selects the pair using
     `(W::BITS, M, V::VLENB)`. A new `VLENB` needs a new pair of strings; the
     current V strings hardcode `zve32x_zvl128b`.

5. Backend support (only where the backend actually supports it):

   **remu** (`crates/remu/harness/src/isa_dispatch.rs`):
   - add a `RemuIsaKind` variant and a `from_isa_spec_or_panic` match arm
   - add the `spawn_remu!` arm in `crates/remu/debugger/src/boot.rs`
   - import the alias in `crates/remu/debugger/src/boot.rs`

   **cosim** (`crates/remu/simulator/simulators/cosim/src/supported_isa.rs`):
   - add a `CosimIsaKind` variant and a `try_from_isa_spec` match arm
   - add `impl CosimIsa for <Alias> {}` in `ffi.rs` if the DPI channel
     supports its XLEN
   - add the `spawn_cosim!` arm in `crates/remu/debugger/src/boot.rs`
   - cosim's model key comes from `P::ISA::ISA_STR`; it must match what
     the root `rtl_cli` accepts via `just dump --isa <str>`. Check the RTL parser in `crates/rtl/core/src/isa.rs` independently

   **spike** uses `P::ISA::SPIKE_ISA_STR`; no per-ISA string belongs in the
   backend.

6. Add or update tests:

   - `crates/remu/isa/src/isa/isa.rs`: extend `attributes_follow_the_parameters`
   - `crates/remu/isa/src/isa/mod.rs`: parsing tests for the new spelling
   - decode tests in `crates/remu/simulator/simulators/remu` when the new variant
     changes which instructions are legal (see `decode_w_m_requires_the_m_bit`)

## Adding a new extension axis

Classify it before touching code:

- **No state layout** (A, C, ...): add a `const A: bool = false` parameter to
  `Isa` (and update aliases), update `Isa::misa()` and `Isa::strings()`, then
  gate decode arms with `P::ISA::HAS_A`. Keep it compile-time; do not reintroduce
  a runtime `misa` check just for a scalar extension.
- **State layout** (D, another vector kind): add a config type/trait like
  `VConfig` and a type parameter/associated state; `IsaDef` and `RiscvReg`
  must carry it. Runtime booleans would force the state to be always present
  (or boxed), which is a layout decision, not an ISA string decision.

Rule of thumb: **type/const parameters encode layout; scalar extension bits
encode semantics.** The `Isa` decoder is already a single source of truth.

## Adding a V config

1. Add an alias in `crates/remu/isa/src/isa/v.rs`:

   ```rust
   pub type Zve64xZvl256b = V<32, VectorCsrFields>;
   ```

   `VrState` becomes `[[u8; 32]; 32]` automatically. Use a different `S` only
   if the CSR state layout also changes.

2. Update `Isa::strings()` for the new `VLENB` and, if needed, `ExtensionSpec`
   / `IsaBase` parsing.

3. Update the backend matrices. cosim supports RV32I, IM, IMF and RV64I, IM; do not add a Zve arm there without RTL support.

## Do not

- Do not reintroduce `for_each_isa!`, `RV32IM` marker structs, or a manual
  `impl IsaDef` per variant.
- Do not add a `COSIM_ISA_STR`/`MISA`/`HAS_M` copy to a backend or alias; use
  `P::ISA::ISA_STR`, `P::ISA::SPIKE_ISA_STR`, and `P::ISA::HAS_M`.
- Do not make a layout-bearing extension a runtime bool. The state type and
  its size must be known at compile time.
- Do not use bare `mod`; declare new files with `remu_macro::mod_pub!` or
  `mod_prv!`.

## Verification

```nu
cargo test --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets

# remu backend (use --batch to avoid the interactive prompt)
just run-app hello_world target=<target> --batch

# cosim backend, for a supported variant
just run-app hello_world target=<target> backend=cosim difftest=remu sim-opt=watchdog=3x5 --batch

# microbench sanity
just run-app microbench target=riscv32im app-args=ref --batch
```

Use the default `nix develop` shell for cosim. The first run may invoke the workspace's `rtl_cli` and Verilator to build its model.
