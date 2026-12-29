# RTL design guidelines

## Interfaces and bundles

Use [`interface!`](../nzea/dsl/README.md#reusable-modules) for module ports. Declare each port's direction and type once. The macro implements `Interface` and generates `ports`, `bind` and `instance`. Set `Generator::Io<'a>` to the generated type, return its arguments from `parameters` and use the bound IO passed to `architecture`. Call existing validators in `validate_parameters` before computing the port types.

Parameterize the declaration when widths, vector lengths or payload types vary. [`CacheIo`](cache/src/lib.rs) takes a borrowed parameter and serves both caches. Its upstream LiteBus includes write fields only for a writable cache.

Use `#[when(cfg.isa.has_f)]` for a port that exists only in some configurations, as in [`CoreIo`](core/src/core.rs). Forward matching optional ports with `link!(io.fp_trace := core.fp_trace)`. A one-sided omission fails elaboration. Handle conversion or termination explicitly.

Pass build inputs to the generator even when they do not affect its ports. For example, [Tile](tile/src/fabric.rs) uses `Core(core_config, &map.mmio_ranges()).instantiate(c)`. Only `core_config` determines the interface. The enclosing platform selects the MMIO ranges.

Use `generator.instantiate(c)` for automatic naming. Reserve `generator.instantiate_named(c, name)` for a required hierarchy path or a name supplied by the platform. To share a definition, import `nzea::Interface` and use `Io::instantiate_named(c, name, &def)` to inherit the active clock and reset at each instance. Use `Io::instance` for manual wiring.

Use `extra_ports` when a single interface cannot express the layout. [`NzeaTile`](tile/src/lib.rs) changes the direction and type of `ram` with the memory choice. It selects `TileLocalRamIo` or `TileExternalRamIo` and binds the matching interface on each side. Reserve name-based connections for generic forwarding such as the DDR pins selected by [`BoardLogic`](fpga/src/board.rs).

Use [`bundle!`](../nzea/dsl/README.md#nested-bundles-and-handshakes) for a hardware aggregate that travels as one value. Use an ordinary Rust struct to group existing signals or state inside a generator.

### Typed field access

When the field names are known in the source, declare them once in `bundle!` and access them as Rust fields. For example, [`Core`](core/src/core.rs) reads `valid` and `next_pc` from `middle.backend.flush` using the [`Flush`](core/src/signals.rs) declaration. A misspelled field then fails during Rust compilation.

Parameterize widths and vector lengths. Use `#[when(...)]` for known fields that are present only in some configurations, such as the write signals in [`LiteRequest`](common/src/fabric/bus.rs). The bound field is an `Option` and the disabled field occupies no hardware port. Use `Valid(T)` or `Decoupled(T)` to retain the payload's fields through a handshake.

Keep the typed view across module boundaries. When a register, mux, memory or vector element yields a raw `Value`, restore its fields with `T::view(value)` or `T::bind(value)` before using it. Reserve `Value::field(name)` for the binding layer and for generic code that discovers field names at elaboration.

### Connecting protocols

Group signals that share a protocol and lifetime in one bundle. Declare the link from the producer's perspective and mark return paths with `Flipped`. Connect the whole link at the parent. Keep arbitration, conversions and independent controls explicit.

In [`Core`](core/src/core.rs), `back.backend := middle.backend` inside [`link!`](../nzea/dsl/README.md#chaining-connections) sends `moved`, `mem_offset` and `flush` to Back. The same connection returns `moved.ready`, `retire` and `forward` to Middle, with `retire.ready` flowing back to Back. The separate `front.feedback := back.feedback` carries predictor updates and branch resolution. Core still selects the redirect target and derives `issued` from `moved.fire()`.

```rust
link! {
    io.ibus := Buffer::ro(Skid).flush_on(redirect.valid) := front.ibus;
    io.dbus := Buffer::rw(Skid) := back.dbus;
}
```

Both [buffers](common/src/fabric/buffer.rs) inherit the active clock domain and take their name from the target. The read-only buffer can flush requests and queues two responses. The writable buffer passes responses straight through. Choose `Slice` or `Skid` explicitly for the request path.

The [Tile fabric](tile/src/fabric.rs) instantiates one crossbar and binds its vectors to typed ports. With instruction caching disabled, `link!(xbar.ibus := WidenUser := RoToRw := core.ibus)` expands to `core.ibus.via(RoToRw).via(WidenUser).to(xbar.ibus)`. The first adapter fills the write fields with zeros. The second widens request metadata to the crossbar's user width and restores the original width on responses. With caching enabled, `ICache(icfg)` takes the place of `RoToRw`. Keep cache policy, cacheable ranges and outstanding limits explicit.

Use [`#[flatten]`](../nzea/dsl/README.md#connecting-a-bundle-across-existing-ports) when a logical group must preserve the existing external port names. For example, `middle.backend.moved.ready` in Rust keeps the Pulse path `moved.ready` and the RTL name `moved_ready` inside Middle.

### Port and field names

Use the Rust member name as the RTL name. Write internal ports and bundle fields in `snake_case`, including dynamically constructed fields. For example, [`LiteBusCdcIo`](common/src/fabric/cdc.rs) declares `near_clock: Input(Clock)`. The module, its parent and the generated RTL all use `near_clock`. Lowering joins nested names with underscores, so the ALU's `input.a` becomes `input_a`.

Reserve `as "…"` for names required by an external interface. Current examples include the [SystemVerilog FPU](core/src/fp/FpIssue.sv), [subject shims](../../subjects/README.md), [DDR pins](fpga/src/ddr3.rs) and [course modules](lab/src/generators). When changing internal names, update their testbenches, constraints and current Pulse expressions together. Keep scripts for historical traces tied to the names in those traces.

### Register and wire names

Use [`#[nzea::named]`](../nzea/dsl/README.md#registers-and-wires) on hardware builders and write `let valid = domain.reg_init(zero);` or `let ready = c.wire(Bool);`. The Rust binding supplies the name. Calls without a binding also work. For multiple copies of a helper, use a naming scope at the call site when the prefix helps identify the datapath, as in [Core](core/src/core.rs) and its [bus buffers](common/src/fabric/buffer.rs).

Use `*_named` when a constraint, testbench, probe or Pulse expression depends on an exact name. Automatic suffixes can change as the circuit evolves.

## Configuration validation

Define each constraint once, next to the configuration or interface that needs it. Every entry point that accepts a configuration should call the same validator. A CLI check alone leaves Rust callers unprotected.

### Choosing the owner

| What the rule depends on | Where to check it | Cache example |
|---|---|---|
| Configuration fields and their operating context | The configuration's `validate` method, with any required context passed explicitly | `CacheConfig::validate(width)` checks sets, ways, line size, replacement limits, bus word size and tag space |
| The assembled interface | The parameter type that connects the modules | `CacheParameter::validate()` checks LiteBus widths, outstanding requests and cacheable windows |
| A specific generator's interface | The generator's `validate()` method | `ICache` requires read-only access and `DCache` requires read-write access |
| Command syntax, target selection or resource budget | The CLI | Flag aliases, target-specific options and the 1 MiB cache generation limit |

Use one public validator when all consumers can supply the required context. Expose a separate partial check only when a caller needs its result independently. Check inputs before computing derived values such as logarithms, divisions or bit slices.

The CLI parses cache options first. Once the core width is known, `Cache::resolve` calls `CacheConfig::validate(width)` before applying CLI resource limits. Report errors with the corresponding `--icache` or `--dcache` flag. Rust generators reach the same validator through `CacheParameter::validate()`.

Model dependent options together when the type can rule out invalid combinations. `CacheConfig::access` describes the requests a cache accepts on its upstream port. Only `CacheAccess::ReadWrite(WritePolicy)` carries a write policy. A `ReadOnly` cache can still refill its lines. The names `ICache` and `DCache` describe the modules attached to the instruction and data buses in the tile.

### Reporting failures

Use `remu_macro::require!` for a precondition in a function returning `Result`. State the condition that must hold. The macro evaluates it once and returns the first error. It constructs the error only on failure.

Put reusable checks in [`remu_macro/src/require.rs`](../remu/macro/src/require.rs) when multiple modules share the same rule and diagnostic. Keep field names, limits and combinations of checks with the owning module. For example, `require_power_of_two!` accepts a positive power of two at or above the supplied minimum. The cache and the lab shifter select their own minima.

```rust
use remu_macro::{require, require_power_of_two};

fn validate_line(line_bytes: u32) -> Result<(), String> {
    require_power_of_two!("lineBytes", line_bytes, 4);
    require!(
        line_bytes.checked_mul(8).is_some(),
        "lineBytes {line_bytes} overflows the line bit width"
    );
    Ok(())
}
```

The format string form of `require!` produces a `String`. For another error type pass an expression, for example `require!(has_alu, invalid("--alu requires a target containing an ALU"))` in the CLI. Keep parsing branches and I/O error propagation in ordinary Rust.

Propagate validation errors with `?` at fallible entry points. Convert errors to the caller's error type at the boundary. In an infallible generator, call the same validator with a descriptive `expect` before building ports or deriving widths. Reserve `assert!` for internal invariants such as matching vector lengths. These checks run in Rust during elaboration and produce no hardware.

Test legal boundaries and invalid inputs in the owning crate. In the CLI, test diagnostics and CLI-only limits. A configuration can be legal for the hardware and still exceed the CLI's resource budget.

## Stateful logic

Keep each register with the logic that updates it. Use Rust helpers to group related state, and let the parent connect the helpers and arbitrate shared resources. This keeps the generated module hierarchy intact.

Derive names for bus-local state inside the helper with `c.name_scope_for(...)`. The [LiteBus buffers](common/src/fabric/buffer.rs) take their prefix from the far request port, so passing `io.ibus` gives `ibus_head_valid` without repeating the port name at the call site.

Use [`when!`](../nzea/dsl/README.md#conditional-connections) for conditional connections. List mutually exclusive actions in priority order, with the highest priority first and an optional `_` fallback last. Use separate calls for actions that can happen together, as in the [response buffer](common/src/fabric/buffer.rs) where push and pop advance different pointers. Across independent writes to the same destination, the last active connection wins. Use `mux` when selecting a value for an expression.

For example, [the cache backend](cache/src/backend.rs) separates the refill engine from the miss tracker. A cacheable refill can finish before the upstream consumer accepts the response. The engine can return to idle, but the tracker must keep the active miss until the consumer accepts the data. The [refill backpressure test](cache/tests/cache.rs) queues a second read of the same line to check both the held response and the number of downstream reads.

## Simulation statistics

Keep instrumentation in [`rtl_common::stat`](common/src/stat.rs). The nzea DSL supplies the clock domain and handshake signals. The RTL layer chooses what to count, how to group it and which names to expose to tools.

```rust
use rtl_common::stat::{channel, stats};

stats! {
    core.fetch("Instruction fetch") {
        ibus_resp("fetch responses consumed") => channel(io.ibus.resp),
        fetch_fire => front.out.fire(),
    }
}
```

The final path segment names the report region. The preceding segments form the counter prefix, with the last of those segments as the source. This example puts `stat_core_fetch_fire` in the `fetch` region with source `core`. Descriptions in parentheses are optional. Keep names and descriptions stable when migrating existing counters.

Each Boolean event increments a 64-bit counter on the active clock. [`channel(port)`](common/src/stat/events.rs) counts transfers under the declared name, backpressure cycles under `_stall` and cycles without a valid payload under `_idle`. These conditions partition the cycles outside reset. Import `ChannelEvents` to select `.stall()` or `.idle()` individually. [Core](core/src/core.rs) uses `.stall()` to preserve the public name `stat_core_ibus_stall`.

Use `sample(value)` to capture a multi-bit value on each active clock edge. [BenchTimer](device/src/bench_timer.rs) samples its existing step counters and implements `StatEvent` locally for its cycle histogram.

Wrap elaboration in `with_stats` to enable collection. Outside that session, `stats!` skips every expression, including `#[when(...)]` configuration guards. Use [`rule(expr, unit, digits)`](core/src/middle.rs) for a calculated metric such as IPC. Use `StatScope::count` for dynamically named events and `StatScope::stat` for explicit clocks or direct counter writes.
