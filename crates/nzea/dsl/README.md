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

fn counter(width: u32) -> Circuit {
    assert!(width > 0);
    let c = Circuit::with_ports("Counter", &CounterIo::ports(width));
    let io = CounterIo::bind(&c);
    let domain = c.domain(io.clk, io.reset);
    let count = domain.reg_init("countReg", io.count.zero());
    when(io.enable, || {
        count.connect((count + count.one()).bits(width - 1, 0));
    });
    io.count.connect(count);
    assert!(c.verify());
    c
}

let design = counter(8);
assert!(!design.bytecode().is_empty());
```

### Choosing a construction context

Pass a `Domain` to helpers that create registers or memories. Combinational helpers take their input signals directly. Use `value.circuit()` or `domain.circuit()` for a new wire or a literal with an independent width. Pass `&Circuit` explicitly at module boundaries and when there is no input signal or domain to supply it.

- `when(cond, body)` emits a branch in the circuit that owns `cond`. It supports `elsewhen` and `otherwise`. The explicit `c.when(cond, body)` also checks that `cond` belongs to `c`. Rust control flow runs at elaboration. Keep the chain together to preserve last-connect priority. Declare shared wires or registers in the enclosing scope because values created in a branch are local to it.
- `x.zero()` and `x.one()` preserve integer width and signedness. `x.uint_like(3)` creates an unsigned literal with the width of an unsigned `x`. Literals must fit, so `SInt(1)` cannot represent positive one. Clocks, resets and aggregates have no integer literal.
- `x.eq_uint(3)` is equivalent to `x.eq(x.uint_like(3))`. The same rule applies to `neq_uint`, `lt_uint`, `leq_uint`, `gt_uint` and `geq_uint`. Use an explicitly sized literal when comparing at a different width.
- `prefix_add(name, a, b, cin)` returns the width-preserving sum and carry. `prefix_sub(name, a, b)` returns the difference and **borrow**. `prefix_lt(name, a, b)` is the unsigned comparison. These build an explicit prefix network for equal-width operands. Use ordinary operators when the synthesis tool should choose the implementation.
- `mux_1h(select, values)` takes one select bit per equal-width unsigned input.
- `Bool` lowers to `UInt(1)`. FIRRTL infers expression widths. Addition preserves carry; `connect` requires matching widths, so wrapping is explicit. `bits(hi, lo)` includes both endpoints.
- `pad(n)` extends to at least `n` bits, using the sign for `SInt` and zeros for `UInt`. A dynamic shift takes an unsigned amount. `x << amount` grows by `2^amount.width() - 1` bits; `x.shl_fixed(amount)` and `x >> amount` preserve the input width. Right shift is arithmetic for `SInt`.
- A one-bit reset is synchronous. Use an `AsyncReset` port for asynchronous reset. `reg` has no reset initialization.
- `define` builds a child module once. Reuse the returned definition with `instance`; use `Io::instance` to bind its ports. Parent and child values must connect through instance ports, not captured Rust references.
- `decoupled(payload)` declares a producer-facing bundle with a flipped `ready`. Bind the consumer as an input and the producer as an output. A Skid flush clears queued entries on the clock edge but does not withdraw an already visible transfer on that edge.

## Signal names and synthesis attributes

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
let state = State::reg_init(domain, "current", Idle);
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

`c.domain(clock, reset)` returns a copyable handle scoped to the circuit. `domain.reset()` returns the original reset signal with its polarity and type unchanged. Only a one-bit synchronous reset can directly drive a `when` condition. Different domains can coexist. Clock-domain crossings still need explicit logic. `domain.reg` and memory contents have no reset initialization.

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

- `domain.reg_enable(name, data, enable)` captures on enabled edges and otherwise holds. The payload has no reset initialization.
- `mem` has a combinational read; `sync_read_mem` has a one-cycle read. Both have one synchronous write port. Bind each port once, using its enable instead of putting the binding inside a `when`.
- Addresses are unsigned, `max(1, ceil(log2(depth)))` bits. Keep addresses below `depth`. Disabled read data and same-address read/write results are unspecified.
- `write_masked(addr, data, enable, mask)` expects the payload shape with one enable bit per integer leaf. For example, `UInt(8).vector(4)` uses `Bool.vector(4)`, not a flat `UInt(4)`. An unmasked write enables all leaves.
- The [FIFO example](examples/fifo.rs) accepts width and depth at runtime. Capacity is exactly `depth`, with no combinational data bypass. A full FIFO accepts a replacement on a pop, so downstream ready can affect upstream ready. Flush clears the queue at the edge. Use `skid_in(domain, name, flush, input, output)` to cut the ready path. With separate clock and reset signals, use `skid(name, clock, reset, flush, input, output)`.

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
- `generator.instantiate(parent, "child")` defines a child and returns its typed IO. For multiple instances of the same definition, call `let def = generator.define(parent)` once and use `ForwardIo::instance(&parent.instance("child", &def))` for each name.
- `define_with(parent, |child, io| ...)` lets a child use additional build context with the same validated ports. Override `definition_name` when parameters determine the module name. See [Core](../../rtl/core/src/core.rs) and [LocalRam](../../rtl/device/src/local_ram.rs).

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

Use `.value()` to pass the whole aggregate to a register, mux or other operation on `Value`. For example, `Request::view(domain.reg_enable("last", io.req.bits.value(), io.req.fire()))` restores field access on a registered payload. `Request::bind(value)` returns the fields alone for destructuring. Pass `io.req.untyped()` to helpers such as `fifo` or `skid` that use a raw payload.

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

## External RTL

`c.ext_module("AddThree", "Increment", &ports, &[("WIDTH", 8), ("AMOUNT", 3)])` declares the FIRRTL symbol `AddThree` for an external Verilog module `Increment`. Pass the definition to `c.instance` as usual. Parameters currently support `u32` values. Supply the Verilog implementation separately to the simulator or synthesizer; the generator emits only the reference. See the [joint simulation](tests/external.rs).

`verify()` checks MLIR invariants. It does not replace `firtool` lowering, synthesis checks or RTL simulation. The [behavior tests](tests/behavior.rs) lower bytecode and simulate the result using Icarus Verilog.
