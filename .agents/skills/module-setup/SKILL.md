---
name: module-setup
description: Create or reorganize Rust modules using the workspace's remu_macro declarations and explicit re-exports.
---

# Module declarations

Use the macros from `crates/remu/macro` for every file-backed module in the workspace, including integration-test helpers. The owning package declares `remu_macro.workspace = true`. A package that uses the macros only in tests can use a dev-dependency.

Choose the declaration by visibility. It works for both `src/name.rs` and `src/name/mod.rs`.

| Intended visibility | Declaration |
|---|---|
| Private | `remu_macro::mod_prv!(parser, helpers);` |
| Public | `remu_macro::mod_pub!(reg, bus);` |
| Within the crate | `remu_macro::mod_pub!(crate, flow);` |
| Within the parent module | `remu_macro::mod_pub!(super, helpers);` |

1. Add the file and merge its name into the existing declaration. Group modules by visibility and keep a single call of each macro per file.
2. Choose the narrowest useful visibility. Prefer exposing a module directly when most of its public items belong in the API.
3. Follow declarations with explicit re-exports. List every symbol, including in a prelude. Introduce aliases with `as` where needed.
4. Verify the relevant package with `cargo test --locked -p <package>` in the workspace Nix shell.

```rust
remu_macro::mod_prv!(parser, error);
remu_macro::mod_pub!(prelude);

pub use error::ParseError;
pub use parser::parse;
```

Inline modules such as `mod tests { ... }` keep their normal Rust syntax. The bootstrap in `crates/remu/macro/src/lib.rs` uses direct declarations to define the macros themselves. Keep `#[macro_export]` definitions with their local uses. Downstream crates may import them by name.

`remu_macro` also provides `require!` and `require_power_of_two!` for validation. Hardware interfaces, bundles and links belong to the nzea DSL in `crates/nzea/dsl` and its procedural macros in `crates/remu/proc_macro/src/nzea`.
