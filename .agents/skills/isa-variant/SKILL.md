---
name: isa-variant
description: Add a new ISA variant or extension to remu. Covers Isa<W, M, V> aliases, V<VLENB, CSR> configs, IsaSpec parsing, backend support matrices, and boot dispatch.
---

## Design (read first)

- `Isa<W: Xlen, const M: bool = false, V: VConfig = NoV>` in
  `remu_isa/src/isa/isa.rs` is the type-level ISA tag. `W` is the machine word,
  `M` is the M-extension bit, `V` is the vector layout.
- `IsaDef` in `remu_isa/src/isa/mod.rs` is the projection trait used by generic
  code (`I::XLEN`, `I::VConfig`, `I::HAS_M`, ...). It is implemented once, by a
  blanket impl for `Isa<W, M, V>`; there are no marker structs and no per-ISA
  `impl IsaDef`.
- `V<const VLENB: usize, S: VectorCsrState = ()>` in `remu_isa/src/isa/v.rs`
  is the vector config: `VLENB` bytes per register, `S` the CSR state layout.
  `NoV = V<0>` (zero-sized vector state), `Zve32xZvl128b = V<16, VectorCsrFields>`.
- `misa`, `HAS_M`, and both ISA strings are computed by `Isa` const methods, not
  duplicated per alias. `ISA_STR` is the canonical `riscv*` spelling; `SPIKE_ISA_STR`
  is Spike's `rv*` spelling.
- Backend support is **not** in the ISA table: each backend owns its matrix
  (`RemuIsaKind`, `NzeaIsaKind`).

## Adding a variant from existing axes

Example: `RV64IM_zve32x_zvl128b`.

1. Add the alias in `remu_isa/src/isa/isa.rs`:

   ```rust
   pub type RV64IM_zve32x_zvl128b = Isa<u64, true, Zve32xZvl128b>;
   ```

2. Re-export it from `remu_isa/src/isa/mod.rs`:

   ```rust
   pub use isa::{..., RV64IM_zve32x_zvl128b};
   ```

3. Make it parseable. Add an `IsaBase` or `ExtensionSpec` variant only if the
   new spelling is not already covered:

   - `IsaBase`: `Rv32I`, `Rv32Im`, `Rv64I`, `Rv64Im` (base prefix, before `_`)
   - `ExtensionSpec`: `None`, `Zve32xZvl128b` (suffix after `_`)

   Update the corresponding `FromStr` match in `remu_isa/src/isa/mod.rs`.
   `IsaSpec::from_str` accepts both `riscv64im` and
   `riscv64im-unknown-none-elf`.

4. Update `Isa` const methods if the combination is new:

   - `Isa::misa()` — XLEN + M bit; add a new bit only for a new extension.
   - `Isa::strings()` — the `(canonical, spike)` match is keyed by
     `(W::BITS, M, V::VLENB)`. A new `VLENB` needs a new pair of strings; the
     current V strings hardcode `zve32x_zvl128b`.

5. Backend support (only where the backend actually supports it):

   **remu** (`remu_harness/src/isa_dispatch.rs`):
   - add a `RemuIsaKind` variant and a `from_isa_spec_or_panic` match arm
   - add the `dispatch_remu!` arm in `remu_cli/src/boot/mod.rs`
   - import the alias in `remu_cli/src/boot/mod.rs`

   **nzea** (`remu_simulator/simulators/nzea/src/supported_isa.rs`):
   - add a `NzeaIsaKind` variant and a `try_from_isa_spec` match arm
   - add `impl NzeaIsa for <Alias> {}` in `nzea_ffi.rs` if the DPI channel
     supports its XLEN
   - add the `dispatch_nzea!` arm in `remu_cli/src/boot/mod.rs`
   - nzea's model key comes from `P::ISA::ISA_STR`; it must match what
     nzea's `just dump --isa <str>` accepts

   **spike** uses `P::ISA::SPIKE_ISA_STR`; no per-ISA string belongs in the
   backend.

6. Add or update tests:

   - `remu_isa/src/isa/isa.rs`: extend `attributes_follow_the_parameters`
   - `remu_isa/src/isa/mod.rs`: parsing tests for the new spelling
   - decode tests in `remu_simulator/simulators/remu` when the new variant
     changes which instructions are legal (see `decode_w_m_requires_the_m_bit`)

## Adding a new extension axis

Classify it before touching code:

- **No state layout** (A, C, ...): add a `const A: bool = false` parameter to
  `Isa` (and update aliases), update `Isa::misa()` and `Isa::strings()`, then
  gate decode arms with `P::ISA::HAS_A`. Keep it compile-time; do not reintroduce
  a runtime `misa` check just for a scalar extension.
- **State layout** (F/D, another vector kind): add a config type/trait like
  `VConfig` and a type parameter/associated state; `IsaDef` and `RiscvReg`
  must carry it. Runtime booleans would force the state to be always present
  (or boxed), which is a layout decision, not an ISA string decision.

Rule of thumb: **type/const parameters encode layout; scalar extension bits
encode semantics.** The `Isa` decoder is already a single source of truth.

## Adding a V config

1. Add an alias in `remu_isa/src/isa/v.rs`:

   ```rust
   pub type Zve64xZvl256b = V<32, VectorCsrFields>;
   ```

   `VrState` becomes `[[u8; 32]; 32]` automatically. Use a different `S` only
   if the CSR state layout also changes.

2. Update `Isa::strings()` for the new `VLENB` and, if needed, `ExtensionSpec`
   / `IsaBase` parsing.

3. Update the backend matrices. nzea currently supports only the base I/M
   variants; do not add a Zve arm there without RTL support.

## Do not

- Do not reintroduce `for_each_isa!`, `RV32IM` marker structs, or a manual
  `impl IsaDef` per variant.
- Do not add a `NZEA_ISA_STR`/`MISA`/`HAS_M` copy to a backend or alias; use
  `P::ISA::ISA_STR`, `P::ISA::SPIKE_ISA_STR`, and `P::ISA::HAS_M`.
- Do not make a layout-bearing extension a runtime bool. The state type and
  its size must be known at compile time.
- Do not use bare `mod`; declare new files with `remu_macro::mod_pub!` or
  `mod_prv!`.

## Verification

```bash
cargo test --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets

# remu backend (use --batch to avoid the interactive prompt)
just run-app hello_world <target> --platform remu -- --batch --startup continue

# nzea backend, for a supported variant
just run-app hello_world <target> --platform remu -- \
    --platform nzea --batch --startup continue --sim-opt watchdog=3x5

# microbench sanity
just run-app microbench riscv32im --platform remu --app-args ref -- \
    --platform remu --batch --startup continue
```

The first nzea run may rebuild its model; a failure in nzea's RTL dump is an
external nzea issue, not a remu ISA change.
