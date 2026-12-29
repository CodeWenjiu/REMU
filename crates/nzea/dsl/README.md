# nzea

`nzea` is a Rust RTL generator backed by `nzea_circt`. The generator builds FIRRTL operations directly in an MLIR context. There is no intermediate Rust expression tree or FIRRTL text parser.

## Running the example

In the repository development shell:

```sh
cargo test -p nzea_circt -p nzea
cargo build -p nzea --examples
target/debug/examples/skid 32 | firtool --format=mlir --disable-all-randomization
target/debug/examples/fifo 32 1024 | firtool --format=mlir --disable-all-randomization
just dump-rust --target int-path --isa riscv32i --out-dir build/rust/riscv32i/int-path
```

The [Skid example](examples/skid.rs) accepts the payload width at runtime. Its standard output is **binary MLIR bytecode**; pipe it to `firtool` or redirect it to a `.mlirbc` file. Use `Circuit::mlir()` for inspection. The build links `MLIRCAPIIR`, `CIRCTCAPIFIRRTL` and `CIRCTCAPISV` from `MLIR_INSTALL_PATH` and `CIRCT_INSTALL_PATH`. Keep these libraries and `firtool` from the same pinned toolchain. In particular, `MlirOperationState` is returned by value: its layout in `../circt/src/sys.rs` must match `mlir-c/IR.h`.

## Building a circuit

```rust
use nzea::{Circuit, Type::{Bool, Clock, UInt}, interface, when};

interface! {
    pub struct CounterIo(width: u32) {
        clk: Input(Clock),
        reset: Input(Bool),
        enable: Input(Bool),
        count: Output(UInt(width)),
    }
}

#[nzea::named]
fn counter(width: u32) -> Circuit {
    assert!(width > 0);
    let c = Circuit::with_ports("Counter", &CounterIo::ports(width));
    let io = CounterIo::bind(&c);
    let domain = c.domain(io.clk, io.reset);
    let count = domain.reg_init(io.count.zero());
    when!(io.enable => count.connect((count + count.one()).bits(width - 1, 0)));
    io.count.connect(count);
    assert!(c.verify());
    c
}

let design = counter(8);
assert!(!design.bytecode().is_empty());
```

### Choosing a construction context

Inside a clocked generator, use `c.reg`, `c.reg_init` or `c.reg_enable` for local registers. Pass `c.current_domain()` to helpers that take a `Domain` for registers or memories. Combinational helpers take their input signals directly. Use `value.circuit()` or `domain.circuit()` for a new wire or a literal with an independent width. Pass `&Circuit` explicitly at module boundaries and when there is no input signal or domain to supply it.

- Use [`when!`](#conditional-connections) for conditional connections and `sel.mux(a, b)` to select a value. Rust `if` chooses which hardware to build during elaboration.
- `x.zero()` and `x.one()` preserve integer width and signedness. `x.uint_like(3)` creates an unsigned literal with the width of an unsigned `x`. Literals must fit, so `SInt(1)` cannot represent positive one. Clocks, resets and aggregates have no integer literal.
- `x.eq_uint(3)` is equivalent to `x.eq(x.uint_like(3))`. The same rule applies to `neq_uint`, `lt_uint`, `leq_uint`, `gt_uint` and `geq_uint`. Use an explicitly sized literal when comparing at a different width.
- `prefix_add(name, a, b, cin)` returns the width-preserving sum and carry. `prefix_sub(name, a, b)` returns the difference and **borrow**. `prefix_lt(name, a, b)` is the unsigned comparison. These build an explicit prefix network for equal-width operands. Use ordinary operators when the synthesis tool should choose the implementation.
- `mux_1h(select, values)` takes one select bit per equal-width unsigned input.
- `Bool` lowers to `UInt(1)`. FIRRTL infers expression widths. Addition preserves carry; `connect` requires matching widths, so wrapping is explicit. `bits(hi, lo)` includes both endpoints.
- `pad(n)` extends to at least `n` bits, using the sign for `SInt` and zeros for `UInt`. A dynamic shift takes an unsigned amount. `x << amount` grows by `2^amount.width() - 1` bits; `x.shl_fixed(amount)` and `x >> amount` preserve the input width. Right shift is arithmetic for `SInt`.
- A one-bit reset is synchronous. Use an `AsyncReset` port for asynchronous reset. `reg` has no reset initialization.
- `define` builds a child module once. Reuse the returned definition with `instance`; use `Io::instance` to bind its ports. Parent and child values must connect through instance ports, not captured Rust references.
- `decoupled(payload)` declares a producer-facing bundle with a flipped `ready`. Bind the consumer as an input and the producer as an output. A Skid flush clears queued entries on the clock edge but does not withdraw an already visible transfer on that edge.

### Conditional connections

Each `when!` forms one priority chain. The first true condition selects the active arm. An optional final `_` handles the case where every condition is false. A block can contain several connections, local calculations, loops or nested `when!` calls.

```rust
use nzea::{Domain, Value, when};

fn update<'a>(
    domain: Domain<'a>, flush: Value<'a>, push: Value<'a>, pop: Value<'a>, data: Value<'a>,
) -> (Value<'a>, Value<'a>) {
    let valid = domain.reg_init(flush.zero());
    let bits = domain.reg(data.ty());
    when! {
        flush => valid.connect(flush.zero()),
        push => {
            bits.connect(data);
            valid.connect(flush.one());
        }
        pop => valid.connect(flush.zero()),
    }
    (valid, bits)
}
```

In this example a simultaneous push and pop replaces the payload. A flush takes priority over both. With no active arm, these registers hold their values. Assign a default or cover all paths for a combinational output.

For independent updates use separate calls, such as `when!(push => wr_ptr.connect(!wr_ptr));` and `when!(pop => rd_ptr.connect(!rd_ptr));`. Both updates can happen on the same edge. If separate calls drive the same destination, the last active connection wins. See the [bus buffers](../../rtl/common/src/fabric/buffer.rs).

The macro expands to `when(cond, body)`, `.elsewhen(...)` and `.otherwise(...)`. Rust runs every condition and body once in source order during elaboration. Declare shared signals in the enclosing scope. The closure API remains available, including `c.when(cond, body)` for an explicit circuit check.

The fallback must come last.

```compile_fail
fn invalid(a: nzea::Value<'_>, b: nzea::Value<'_>) {
    nzea::when! {
        a => {},
        _ => {},
        b => {},
    }
}
```

## Signal names and synthesis attributes

### Registers and wires

Use `reg(ty)`, `reg_init(initial)`, `reg_enable(data, enable)` and `c.wire(ty)` directly. Add `#[nzea::named]` to a function or an `architecture` method to use its Rust bindings as hardware names.

```rust
use nzea::{Domain, Type::Bool, Value};

#[nzea::named]
fn stage<'a>(domain: Domain<'a>, data: Value<'a>) -> Value<'a> {
    let c = domain.circuit();
    let valid = domain.reg_init(c.uint(0, 1));
    let bits = domain.reg_enable(data, valid);
    let ready = c.wire(Bool);
    ready.connect(!valid);
    valid.connect(ready);
    bits
}
```

The attribute recognizes direct `let` and struct field initializers, including typed bindings, calls wrapped in `T::view` or `T::bind`, and an enum's `State::reg_init(domain, initial)`. It also uses the collection name for direct constructors in `array::from_fn` and `.map(...).collect()`. It matches constructor names syntactically, so keep unrelated methods with the same name and argument count outside annotated functions. Without a binding or the attribute, the circuit assigns names such as `reg_1` and `wire_1`.

Each module allocates names independently. Repeated bindings get the first free suffix, as in `stage`, `stage_1` and `stage_2`. The allocator skips ports, existing declarations, instances and SystemVerilog keywords. In the counter above, the `count` output leaves `count_1` for the register.

When a helper owns state for a bus, keep `let _scope = c.name_scope_for(bus.req);` alive inside the helper. The scope follows fields and vector indices back to the enclosing port, wire, register or node. For a module or instance port it uses the declared port name, including any alias. For example, passing `io.ibus` to a helper that scopes on `bus.req` gives its `head_valid` register the name `ibus_head_valid`. An expression with no named root leaves the current scope unchanged.

For a custom prefix, call `c.with_name_scope("rx", || stage(domain, data))` or keep `let _scope = c.name_scope("rx");` alive for a block. Nested prefixes join with underscores. Scopes apply to automatic signal names in the current module.

Use `reg_named("sample", ty)`, `reg_init_named("count", initial)`, `reg_enable_named("saved", data, enable)`, `c.reg_with_clock_named("delay", ty, clock)` or `c.wire_named("probe", ty)` for an exact name. For an enum use `State::reg_init_named(domain, "status", initial)`. Explicit names bypass inference and prefixes. Choose a unique SystemVerilog identifier. Naming alone does not keep an unused signal through optimization.

### Ports and nodes

`interface!` and `bundle!` use the Rust member name verbatim and strip the raw identifier prefix (`r#in` becomes `in`). There is no case conversion. For example, `near_reset_n: Input(Bool)` declares a port named `near_reset_n`. When an external interface requires another spelling, use an explicit alias such as `dq_out as "DDR3_DQ_OUT": Output(UInt(width))`. The declaration and all bindings use that external name.

```rust
use nzea::{Circuit, Port::{Input, Output}, Type::UInt, one_hot};

one_hot! { enum Op { Add, Sub } }
assert_eq!(Op::Sub.lit(), 2);
let c = Circuit::with_ports("Select", &[
    Input("op", UInt(Op::WIDTH)), Input("x", UInt(8)), Output("y", UInt(8)),
]);
let x = c.signal("x");
let invert = Op::Sub.is_set(c.signal("op")).node("invert");
let selected = invert.mux(!x, x).dont_touch("selected");
selected.xor_reduce().node_with_attributes("parity", &[("mark_debug", Some("\"true\""))]);
c.signal("y").connect(selected);
assert!(c.verify());
```

`node` names a passive value without preventing optimization. `dont_touch` creates a read-only node with both FIRRTL `DontTouchAnnotation` and SystemVerilog `(* keep *)`. Use the returned value in the datapath; the original expression is not modified. Nonempty attribute lists keep the declaration through FIRRTL lowering. Expressions are emitted as supplied, including any quotes. The synthesizer decides which attributes to honor.

`one_hot!` assigns bit positions in declaration order, up to 64 variants. `lit()` gives the host mask, while `is_set` tests a bit of a hardware field of the declared width. It does not assert that only one bit is set.

## Hardware enums and state transitions

`hw_enum!` declares a Rust enum and an encoding for hardware signals. Use `State::reg_init` to create a register or `State::bind` to view an existing `UInt(State::WIDTH)` as an `EnumValue<'_, State>`. The view checks the signal type and width. Its `value()` method returns the underlying signal.

```rust
use nzea::{Circuit, Port::{Input, Output}, Type::{Bool, Clock, UInt}, hw_enum};

hw_enum! {
    #[width(3)]
    enum State { Idle, Run, Finish, Settle }
}
use State::*;

let c = Circuit::with_ports("Controller", &[
    Input("clock", Clock), Input("reset", Bool),
    Input("start", Bool), Input("done", Bool), Output("state", UInt(State::WIDTH)),
]);
let domain = c.domain(c.signal("clock"), c.signal("reset"));
let state = State::reg_init(domain, Idle);
let next = state.select(|s| match s {
    Idle => state.next_if(c.signal("start"), Run),
    Run => state.next_if(c.signal("done"), Finish),
    Finish => state.variant(Settle),
    Settle => state.variant(Idle),
});
state.connect(next);
c.signal("state").connect(state.value());
assert!(c.verify());
```

Rust runs the closure once per declared variant during elaboration and checks that the `match` is exhaustive. Return expressions from the arms. A `connect` inside the closure would execute for every variant during elaboration. Use separate `when` blocks for independent events such as sending a request and receiving a response in the same cycle.

- `state.is(Run)` compares the whole encoding. `state.variant(Run)` builds a typed literal. `state.next_if(enable, Run)` selects that literal when enabled and holds the current state otherwise.
- `state.select(f)` returns the same enum type and preserves unassigned encodings. For a data result, use `state.select_or(default, f)`. Each result must have the same type as the default and belong to the same circuit.
- Binary codes follow Rust discriminants. The inferred width covers the largest code with at least one bit. Use `#[width(n)]` to retain a wider interface or register. Consecutive codes starting at zero use `mux_tree` with padding and a high-bit check when needed. Sparse codes such as `enum Mode { Read = 1, Write = 5 }` use `mux_lookup`.
- `hw_enum! { #[one_hot] enum Op { Add, Sub } }` and `one_hot!` share the same encoding. Unsigned results use `mux_1h` with a validity check. Zero and multi-bit inputs take the default. Other result types use exact lookup.

An undersized encoding is rejected at compile time.

```compile_fail
use nzea::hw_enum;
hw_enum! { #[width(1)] enum State { Idle, Run, Done } }
```

## Waveform metadata

A split `just dump` writes `trace.json` alongside `filelist.f`. Keep it with the corresponding waveform. A Rust caller can also use `circuit.trace().write(dir)?` with an existing directory. The `nzea_trace` crate owns the versioned format and has no CIRCT or waveform dependencies.

The trace describes each module once and records instance names relative to their parent. Logical field paths use the declared RTL spelling, including explicit `as` aliases. Each leaf records its flattened RTL name, width and effective direction after flips. Vector ports use numeric path segments such as `ins.0.req.bits.addr`. Registers and explicitly kept nodes are included, except for internal vectors. The two canonical handshake layouts identify `Valid` and `Decoupled` channels.

`hw_enum!` exports the variant literals when an enum is bound in a module. `State::reg_init` also records the register's enum type. Pulse can therefore resolve dense, sparse and one-hot constants using the encoding of that build.

```sh
target/release/pulse_cli --wave run.fst eval --trace rtl/trace.json --scope '*dcache' \
    --eval 'sample(top.req.fire, top.req.bits.addr)' \
    --eval 'count(refillState == RefillState.Run)'
```

Pulse reads nzea metadata only when given `--trace FILE`. Keeping a file next to a waveform has no effect on ordinary queries. Pulse checks the selected fields against the actual waveform. Optimization can remove internal ports or registers. Use `--keep-ports` on a simulation dump when the testbench needs those ports. Metadata collection alone adds no preservation attributes. See the [Pulse guide](../../pulse/wave/docs/skills/pulse.md#nzea-waveform-metadata) for instance binding and comparisons.

### Waveform assertions in Rust

`nzea_test::simulate_with_trace` runs the usual `tb` testbench and checks its `BEHAVIOR_PASS` marker. It defines `NZEA_TRACE`, adds a VCD dumper for the whole testbench, and passes `design.trace()` directly to Pulse. Keep the returned simulation alive while reading its temporary files. Use `simulate` for tests that need no waveform.

```rust
use nzea::{Circuit, Decoupled, Port::Input, Type::{Clock, UInt}, decoupled};

let design = Circuit::with_ports("Sink", &[
    Input("clock", Clock),
    Input("req", decoupled(UInt(8))),
]);
let req = Decoupled::bind(design.signal("req"));
req.ready.connect(req.valid.one());

let tb = r#"
module tb;
  reg clock = 0, valid = 1;
  Sink dut(.clock(clock), .req_valid(valid), .req_bits(8'h2a));
  always #5 clock = ~clock;
  initial begin
    #10 valid = 0;
    #10 $display("BEHAVIOR_PASS");
    $finish;
  end
endmodule
"#;
let mut sim = nzea_test::simulate_with_trace(&design, "Sink", tb)?;
let mut sink = sim.dut("tb.dut")?.events("accept = req.fire")?;
assert_eq!(sink.cycles("accept")?, [0]);
assert_eq!(sink.count("req.blocked")?, 0);
assert_eq!(sink.rows("sample(accept, req.bits)")?[0].values, [Some(42)]);
# Ok::<(), nzea_test::WaveError>(())
```

The [cache test](../../rtl/cache/tests/cache.rs) imports shared definitions with `.events(include_str!("../src/cache.pulse"))`. It selects a sampling clock immediately before each rising edge with `.clocked_by("tb", "sample_clock")` so register updates cannot hide a handshake in the VCD.

For an existing waveform, `Pulse::open(path)?` provides raw signal queries. Import `nzea_test::{Pulse, PulseExt}` and call `.with_trace(design.trace())` or `.with_trace_file("rtl/trace.json")?` to enable nzea semantics before selecting a scope. See [native Rust queries](../../pulse/wave/docs/skills/pulse.md#native-rust-queries) for clocks, windows and result types.

## Masked decode

`BitPat::new("b10_?1")` matches a four-bit `UInt`. Patterns start with `b`, read from most to least significant bit, and accept `0`, `1`, `?` and optional `_` separators. `pat.matches(input)` builds a hardware predicate. `pat.overlaps(other)` checks for a common match at elaboration.

```rust
use nzea::{BitPat, Circuit, Port::{Input, Output}, Type::UInt, decode};

let c = Circuit::with_ports("Decode", &[Input("key", UInt(4)), Output("code", UInt(2))]);
let rows = [(BitPat::new("b00??"), 1), (BitPat::new("b1?01"), 2)];
c.signal("code").connect(decode(c.signal("key"), 2, 0, &rows));
assert!(c.verify());
```

`decode` accepts an output width, a default literal and disjoint pattern/literal pairs. It emits parallel matches, not a priority chain or a minimized PLA. Both key and output are limited to 64 bits. For overlapping conditions use `mux_case` to make priority explicit. See the [branch decode test](../core/tests/bru.rs) for an instruction table using `one_hot!`.

## Clock domains and memory

Mark one unconditional input pair with `#[clock]` and either `#[reset(active_high)]` or `#[reset(active_low)]`. Port names and aliases have no effect on domain selection. `Generator::elaborate`, `define` and `define_with` enter the declared domain for the duration of the module body. `instantiate` connects a marked child's inputs to the parent's current domain before returning the child IO. Unmarked interfaces keep all wiring explicit.

```rust
use nzea::{Circuit, Generator, Port::{Input, Output}, Type::{Bool, Clock}, interface};

interface! {
    struct CaptureIo() {
        #[clock]
        clk: Input(Clock),
        #[reset(active_low)]
        reset_n: Input(Bool),
        data: Input(Bool),
        out: Output(Bool),
    }
}

struct Capture;

impl Generator for Capture {
    const NAME: &'static str = "Capture";
    type Io<'a> = CaptureIo<'a>;

    fn parameters(&self) {}

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let saved = c.reg_init(io.data.zero());
        saved.connect(io.data);
        io.out.connect(saved);
    }
}

let c = Circuit::with_ports("Top", &[
    Input("clock", Clock), Input("reset", Bool), Input("data", Bool), Output("out", Bool),
]);
let domain = c.domain(c.signal("clock"), c.signal("reset"));
let _guard = c.enter_domain(domain);
let capture = Capture.instantiate(&c);
capture.data.connect(c.signal("data"));
c.signal("out").connect(capture.out);
assert!(c.verify());
```

Each circuit owns its domain stack. Keep the guard in a named binding such as `_guard` until the end of the scope. For a temporary override use `c.with_domain(other, || unit.instantiate(c))`. Dropping the guard restores the enclosing domain, including during unwinding. Registers and instances are emitted at their call sites. Using a current-domain operation without a domain fails during elaboration.

`c.domain(clock, reset)` takes an active-high reset. For an active-low input use `c.domain_with_polarity(clock, reset_n, ResetPolarity::ActiveLow)`. `domain.reset()` always returns the active-high signal. Automatic polarity conversion requires a synchronous `Bool` or `UInt(1)`. Active-high `AsyncReset` and `Reset` inputs require the same reset type in both domains. Clock-domain crossings still need explicit logic.

Import `nzea::Interface` to use the same domain rules inside a custom `c.define` builder. Bind its ports with `let (io, _guard) = Io::bind_in_domain(child);` and keep the guard alive while building the body. In the parent, `Io::instantiate_named(c, name, &definition)` connects the marked ports to the current domain.

For manual wiring use `Io::instance(&c.instance(name, &definition))`. For an explicit clock use `c.reg_with_clock(ty, clock)`. For an explicit reset use `c.domain(clock, reset).reg_init(initial)`. Memory contents have no reset initialization.

```rust
use nzea::{Circuit, Port::{Input, Output}, Type::{Bool, Clock, UInt}};

let c = Circuit::with_ports("Ram", &[
    Input("clock", Clock), Input("reset", Bool),
    Input("raddr", UInt(5)), Input("waddr", UInt(5)),
    Input("read", Bool), Input("write", Bool),
    Input("in_data", UInt(32)), Output("out_data", UInt(32)),
]);
let d = c.domain(c.signal("clock"), c.signal("reset"));
let ram = d.sync_read_mem("storage", 32, UInt(32));
let data = ram.reader.read(c.signal("raddr"), c.signal("read"));
ram.writer.write(c.signal("waddr"), c.signal("in_data"), c.signal("write"));
c.signal("out_data").connect(data);
assert!(c.verify());
```

- `domain.reg_next(data)` captures on every edge. `domain.reg_next_init(initial, data)` also sets the reset value. Use `reg_next_named` or `reg_next_init_named` with a leading name when an external consumer requires it.
- `domain.reg_enable(data, enable)` captures on enabled edges and otherwise holds. The payload has no reset initialization.
- `mem` has a combinational read; `sync_read_mem` has a one-cycle read. Both have one synchronous write port. Bind each port once, using its enable instead of putting the binding inside a `when`.
- Addresses are unsigned, `max(1, ceil(log2(depth)))` bits. Keep addresses below `depth`. Disabled read data and same-address read/write results are unspecified.
- `write_masked(addr, data, enable, mask)` expects the payload shape with one enable bit per integer leaf. For example, `UInt(8).vector(4)` uses `Bool.vector(4)`, not a flat `UInt(4)`. An unmasked write enables all leaves.
- The [FIFO example](examples/fifo.rs) accepts width and depth at runtime. Capacity is exactly `depth`, with no combinational data bypass. A full FIFO accepts a replacement on a pop, so downstream ready can affect upstream ready. Flush clears the queue at the edge. Use `skid_in(domain, flush, input, output)` to cut the ready path. With separate clock and reset signals, use `skid(clock, reset, flush, input, output)`.

## Reusable modules

Use `interface!` to declare a module's ports. It implements `Interface<'a>` and generates the Rust fields, port list, module binding and instance binding from the same declaration. Each port needs an explicit direction and type.

```rust
use nzea::{Circuit, Generator, Type::UInt, interface};

interface! {
    struct ForwardIo(width: u32, tracing: bool) {
        data: Input(UInt(width)),
        #[when(tracing)]
        trace: Output(Valid(UInt(width))),
        out: Output(UInt(width)),
    }
}

struct Forward {
    width: u32,
    tracing: bool,
}

impl Generator for Forward {
    const NAME: &'static str = "Forward";
    type Io<'a> = ForwardIo<'a>;

    fn parameters(&self) -> (u32, bool) {
        (self.width, self.tracing)
    }

    fn validate_parameters(&self) {
        assert!(self.width > 0);
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        io.out.connect(io.data);
        if let Some(trace) = io.trace {
            trace.valid.connect(c.uint(1, 1));
            trace.bits.connect(io.data);
        }
    }
}

let forward = Forward { width: 8, tracing: false };
let circuit = forward.elaborate();
assert!(circuit.verify());
assert!(ForwardIo::bind(&circuit).trace.is_none());
```

`Generator::parameters` must match the interface arguments. Return `()` for no arguments, the argument itself for one (including a borrowed configuration), or a tuple in declaration order for several. The generated `ForwardIo::ports(width, tracing)` also works directly for inline modules and external definitions.

`#[when(expr)]` evaluates a Rust expression while constructing the port list. A false condition skips the whole declaration, including the type expression. The field has type `Option<_>`. Both `bind` and `instance` look up the external name on the actual module, so the parent never needs to repeat the condition. Missing required ports still fail at binding. For a runtime handshake, use `Valid` or `Decoupled`.

- `generator.ports()` calls `validate_parameters()` before constructing the interface. `elaborate()` builds a standalone circuit and passes its bound IO to `architecture`.
- `generator.instantiate(parent)` defines a child and returns its typed IO. The instance name comes from `Generator::NAME` in ASCII lowercase. Within one parent, repeated instances of `Forward` get the first available names `forward`, `forward_1`, `forward_2` and so on.
- Use `generator.instantiate_named(parent, "child")` when a testbench or a constraint needs a particular hierarchy path. Both forms connect marked clock and reset inputs. Choose a unique SystemVerilog identifier within the parent. CIRCT can rename a reserved word during lowering, leaving the trace metadata with the original spelling.
- Each call builds a fresh definition. Repeated definition names get numeric suffixes across the design, so generators with different parameters can share a base name. For external modules the suffix applies only to the FIRRTL symbol. The Verilog `defname` stays unchanged. To reuse one definition, import `nzea::Interface`, call `let def = generator.define(parent);` once and use `ForwardIo::instantiate_named(parent, "child", &def)` for each instance.
- `define_with(parent, |child, io| ...)` lets a child use additional build context with the same validated ports. Override `definition_name` when parameters determine the module name, as in [LocalRam](../../rtl/device/src/local_ram.rs).

The macro rejects ports without a direction.

```compile_fail
use nzea::{interface, Type::Bool};
interface! { struct MissingDirectionIo() { enable: Bool } }
```

Every port needs a unique external name, even when two conditions are mutually exclusive. Binding by name would otherwise populate both fields from the same port.

```compile_fail
use nzea::{interface, Type::Bool};
interface! {
    struct AmbiguousIo(read: bool) {
        #[when(read)]
        incoming as "pin": Input(Bool),
        #[when(!read)]
        outgoing as "pin": Output(Bool),
    }
}
```

`bundle!` declares a FIRRTL aggregate and a Rust view of its fields. `interface!` declares the input and output ports of a module. Both macros bind nested fields recursively, on the module itself and on its instances. Rust checks field names. Widths and signal flow are checked at elaboration.

```rust
use nzea::{Circuit, Port::Input, Type::UInt, bundle};

bundle! {
    struct Operands(width: u32) {
        a: UInt(width),
        b: UInt(width),
    }
}
let c = Circuit::with_ports("Example", &[Input("in", Operands::ty(32))]);
let operands = Operands::bind(c.signal("in"));
assert_eq!((operands.a + operands.b).width(), 33);
```

### Nested bundles and handshakes

Declare known members once and use Rust field access in the generator. Widths, vector lengths and optional members can all depend on the configuration. Keep `Value::field(name)` inside low-level bindings or generic code that discovers the members of an arbitrary FIRRTL type.

Use a bundle's name and arguments directly inside either macro to retain its Rust fields. `Valid(T)` adds `valid` and `bits`. `Decoupled(T)` also adds a flipped `ready` and provides `fire()` for `valid & ready`. Both wrappers accept scalar types and nested bundles.

```rust
use nzea::{Circuit, Type::{Bool, UInt}, bundle, interface};

bundle! {
    struct Address(w: u32) {
        base: UInt(w),
        offset: UInt(12),
    }
}
bundle! {
    struct Request(w: u32) {
        addr: Address(w),
        data: Valid(UInt(w)),
    }
}
interface! {
    struct CacheIo(w: u32) {
        req: Input(Decoupled(Request(w))),
        accept: Input(Bool),
        store: Output(Bool),
        address: Output(Address(w)),
    }
}
let c = Circuit::with_ports("Example", &CacheIo::ports(32));
let io = CacheIo::bind(&c);
io.req.ready.connect(io.accept);
io.store.connect(io.req.fire() & io.req.bits.data.valid);
io.address.connect(io.req.bits.addr);
assert_eq!(io.req.bits.addr.base.width(), 32);
assert!(c.verify());
```

Inside a bundle, `resp: Flipped(Decoupled(Response(w)))` reverses the whole response channel, including its nested `ready`. An input port reverses the directions of all its fields relative to an output port. The [nested bus test](tests/bundle.rs) exercises both directions across a child instance.

| Declaration inside a macro | Bound field |
|---|---|
| `addr: Address(w)` | A `BundleView` with `.base`, `.offset` and `.value()` |
| `addr: Address::ty(w)` | The whole address as a `Value` |
| `data: Valid(UInt(w))` | `.valid` and a scalar `.bits` |
| `req: Decoupled(Request(w))` | `.valid`, `.ready`, `.fire()` and structured `.bits` |
| `req: decoupled(Request::ty(w))` | A `Value` for use with `Decoupled::bind` |

Use `.value()` to pass the whole aggregate to a register, mux or other operation on `Value`. For example, `Request::view(domain.reg_enable(io.req.bits.value(), io.req.fire()))` restores field access on a registered payload. `Request::bind(value)` returns the fields alone for destructuring. Pass `io.req.untyped()` to helpers such as `fifo` or `skid` that use a raw payload.

Ordinary Rust type expressions, including `valid(...)`, `decoupled(...)`, vector types and configuration-dependent functions, keep their `Value` representation. The macros recognize capitalized calls such as `Address(w)` as bundle constructors, except for built-in types and wrappers. Use `Raw(Factory(w))` for a capitalized function that returns a dynamic `Type`. `Valid::bind` and `Decoupled::bind` expose handshake fields on raw values.

Rust rejects references to missing fields before elaboration. For example, this payload declares only `pc`.

```compile_fail,E0609
use nzea::{Type::UInt, bundle, interface};
bundle! { struct Fetch() { pc: UInt(32) } }
interface! { struct FetchIo() { out: Output(Decoupled(Fetch())) } }
fn inspect(io: FetchIo<'_>) {
    let _ = io.out.bits.instruction;
}
```

### Chaining connections

Read `link!` from the source on the right to the target on the left. Each statement evaluates the source, the adapter expressions in traversal order, and the target once. Statements run in source order. A direct link uses the same connection as `target.connect(source)`, including the reverse paths of a bundle.

A direct link also accepts two optional endpoints of the same type. For example, `link!(io.fp_trace := core.fp_trace)` connects the protocol when both ports exist and emits nothing when both are absent. A missing endpoint on just one side fails elaboration. Handle intentional differences explicitly.

```rust
use nzea::{Adapter, Circuit, Endpoint, Endpoints, Port::{Input, Output}, Type::UInt, Value, link};

struct Invert;

impl<'a> Adapter<Value<'a>> for Invert {
    fn adapt(self, input: Value<'a>, _: &Endpoints<Value<'a>>) -> Value<'a> {
        !input
    }
}

let c = Circuit::with_ports("Example", &[
    Input("data", UInt(8)), Output("a", UInt(8)), Output("b", UInt(8)),
]);
let data = c.signal("data");
link!(c.signal("a") := Invert := data);
data.via(Invert).to(c.signal("b"));
assert!(c.verify());
```

Import `Endpoint` for the method syntax. `via` collects adapters and `to` builds the chain. Each adapter receives the preceding stage's output and the original endpoints. This lets an adapter infer parameters from either end. The last adapter can override `connect` to drive the destination directly. The endpoint type stays the same along a chain. A parameterized bundle can change shape through an explicit adapter.

For a shared multiport component, implement `Nexus` and use `MyPorts::bind_nexus(&nexus)` on a `bundle!` declaration. Declare inputs with `Flipped` and outputs as ordinary fields. Binding respects field aliases and returns `None` for absent optional ports. Each connection uses a field of the same instance. See the [Tile crossbar](../../rtl/tile/src/fabric.rs).

### Connecting a bundle across existing ports

Use `sink.connect(source)` for a whole bundle. A `Flipped` member travels in the opposite direction, and a nested `Decoupled` channel reverses its own `ready` signal.

Add `#[flatten]` to a named `bundle!` port in `interface!` to expose its immediate members as separate hardware ports. The Rust group name stays local to the generator.

```rust
use nzea::{Circuit, Type::{Bool, UInt}, bundle, interface};

bundle! {
    struct Link(w: u32) {
        request: Decoupled(UInt(w)),
        done: Flipped(Bool),
    }
}
interface! {
    struct DeviceIo(w: u32) {
        #[flatten]
        link: Input(Link(w)),
    }
}

let ports = DeviceIo::ports(8);
let c = Circuit::with_ports("Top", &ports);
let device = c.define("Device", &ports, |m| {
    let link = DeviceIo::bind(m).link;
    link.request.ready.connect(m.uint(1, 1));
    link.done.connect(link.request.fire());
});
let io = DeviceIo::bind(&c);
let child = DeviceIo::instance(&c.instance("device", &device));
child.link.connect(io.link);
assert!(c.trace().modules["Top"].channels.contains_key("request"));
assert!(c.verify());
```

The hardware ports are `request` and `done`. The handshake remains intact, so the trace includes `request.ready` and lowering produces `request_ready`. Port order follows the bundle declaration. Use named connections in external RTL when regrouping existing ports.

The flattened field has type `Link<'a>` and supports field access and `.connect()`. It has no aggregate `.value()`. Use a regular bundle port when a register or mux needs the entire value. Put aliases and `#[when(...)]` on individual members. Each external name must be unique across all groups and ordinary ports, including disabled members. Both ends must agree on which members are present and on their hardware types. The DSL checks the complete group before emitting connections.

### Conditional bundle fields

`#[when(condition)]` has the same meaning on a bundle field and on a module port. The condition runs when the type is built. When it is false, the field's type expression is skipped and its hardware signal is absent. Binding a module, instance or stored value returns `None` for that field. A present field is `Some` even when its hardware value is zero.

```rust
use nzea::{Circuit, Type::UInt, bundle, interface};

bundle! {
    struct Request(width: u32, writable: bool) {
        addr: UInt(width),
        #[when(writable)]
        wdata: UInt(width),
    }
}
interface! {
    struct BusIo(writable: bool) {
        req: Input(Decoupled(Request(32, writable))),
    }
}
let c = Circuit::with_ports("Reader", &BusIo::ports(false));
let io = BusIo::bind(&c);
assert_eq!(io.req.bits.addr.width(), 32);
assert!(io.req.bits.wdata.is_none());
```

Use `if let Some(data) = io.req.bits.wdata` to elaborate logic only when the field exists. Use `when!(enable => saved.connect(data));` for a hardware condition on an existing signal.

## External RTL

`c.ext_module("AddThree", "Increment", &ports, &[("WIDTH", 8), ("AMOUNT", 3)])` declares the FIRRTL symbol `AddThree` for an external Verilog module `Increment`. Pass the definition to `c.instance` as usual. Parameters currently support `u32` values. Supply the Verilog implementation separately to the simulator or synthesizer; the generator emits only the reference. See the [joint simulation](tests/external.rs).

`verify()` checks MLIR invariants. It does not replace `firtool` lowering, synthesis checks or RTL simulation. The [behavior tests](tests/behavior.rs) lower bytecode and simulate the result using Icarus Verilog.
