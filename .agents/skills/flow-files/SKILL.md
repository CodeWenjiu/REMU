---
name: flow-files
description: Organize remu operation commands, initialization options and compile-time policies under flow/ at the layer that consumes them.
---

# Flow files

Group the inputs a remu layer accepts under its own `src/flow/`. Use only the files the layer needs.

| File | Responsibility |
|---|---|
| `command.rs` | Runtime commands, often a `clap::Subcommand` enum |
| `option.rs` | Initialization options, often a `clap::Args` struct |
| `generic.rs` | Compile-time policy traits, type parameters and profiles |
| `mod.rs` | Module declarations and explicit re-exports |

Declare the group in its parent, merging with existing declarations of the same visibility.

```rust
remu_macro::mod_pub!(crate, flow);

pub use flow::{BusCmd, BusOption};
```

In `flow/mod.rs`, keep the implementation files private and list the public API explicitly.

```rust
remu_macro::mod_prv!(command, option);

pub use command::BusCmd;
pub use option::BusOption;
```

Use `#[command(flatten)]` for nested argument groups and `#[command(subcommand)]` for a subcommand. For a generic policy, put associated types and parameterized profiles in `generic.rs` and add it to the same declaration. Keep errors and operational logic with the responsible implementation.

Apply the pattern recursively as needed. See `crates/remu/state/src/bus/flow/`, `crates/remu/state/src/reg/flow/` and `crates/remu/simulator/src/flow/`. Hardware configuration stays with each consuming module under `crates/rtl/`.
