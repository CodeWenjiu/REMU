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
use nzea::{Circuit, Type::{Bool, Clock, UInt}, interface};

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
    let count = domain.reg_init("countReg", c.uint(0, width));
    c.when(io.enable, || {
        count.connect((count + c.uint(1, 1)).bits(width - 1, 0));
    });
    io.count.connect(count);
    assert!(c.verify());
    c
}

let design = counter(8);
assert!(!design.bytecode().is_empty());
```

- `prefix_add(c, name, a, b, cin)` returns the width-preserving sum and carry; `prefix_sub(c, name, a, b)` returns the difference and **borrow**. `prefix_lt` is the unsigned comparison. These build an explicit prefix network for equal-width operands; use ordinary operators when the synthesis tool should choose the implementation.
- Rust control flow runs at elaboration. `when`, `elsewhen`, and `otherwise` create hardware branches. A value created in a branch cannot be used outside it; declare a wire or register in the enclosing scope instead. Finish a branch chain before emitting another statement to preserve last-connect priority.
- `Bool` lowers to `UInt(1)`. FIRRTL infers expression widths. Addition preserves carry; `connect` requires matching widths, so wrapping is explicit. `bits(hi, lo)` includes both endpoints.
- `pad(n)` extends to at least `n` bits, using the sign for `SInt` and zeros for `UInt`. A dynamic shift takes an unsigned amount. `x << amount` grows by `2^amount.width() - 1` bits; `x.shl_fixed(amount)` and `x >> amount` preserve the input width. Right shift is arithmetic for `SInt`.
- A one-bit reset is synchronous. Use an `AsyncReset` port for asynchronous reset. `reg` has no reset initialization.
- `define` builds a child module once. Reuse the returned definition with `instance`; use `Io::instance` to bind its ports. Parent and child values must connect through instance ports, not captured Rust references.
- `decoupled(payload)` declares a producer-facing bundle with a flipped `ready`. Bind the consumer as an input and the producer as an output. A Skid flush clears queued entries on the clock edge but does not withdraw an already visible transfer on that edge.

## Signal names and synthesis attributes

`interface!` strips the Rust raw identifier prefix (`r#in` becomes `in`). To use a different external spelling, declare `next_pc as "nextPc": Output(UInt(width))`. Binding a module or instance uses the external name.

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

## Masked decode

`BitPat::new("b10_?1")` matches a four-bit `UInt`. Patterns start with `b`, read from most to least significant bit, and accept `0`, `1`, `?` and optional `_` separators. `pat.matches(&c, input)` builds a hardware predicate; `pat.overlaps(other)` checks for a common match at elaboration.

```rust
use nzea::{BitPat, Circuit, Port::{Input, Output}, Type::UInt, decode};

let c = Circuit::with_ports("Decode", &[Input("key", UInt(4)), Output("code", UInt(2))]);
let rows = [(BitPat::new("b00??"), 1), (BitPat::new("b1?01"), 2)];
c.signal("code").connect(decode(&c, c.signal("key"), 2, 0, &rows));
assert!(c.verify());
```

`decode` accepts an output width, a default literal and disjoint pattern/literal pairs. It emits parallel matches, not a priority chain or a minimized PLA. Both key and output are limited to 64 bits. For overlapping conditions use `mux_case` to make priority explicit. See the [branch decode test](../core/tests/bru.rs) for an instruction table using `one_hot!`.

## Clock domains and memory

`c.domain(clock, reset)` returns a copyable handle scoped to the circuit. Different handles can coexist; there is no global clock or reset. This groups construction, not clock-domain crossing logic. `domain.reg` and memory contents have no reset initialization.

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

- `mem` has a combinational read; `sync_read_mem` has a one-cycle read. Both have one synchronous write port. Bind each port once, using its enable instead of putting the binding inside a `when`.
- Addresses are unsigned, `max(1, ceil(log2(depth)))` bits. Keep addresses below `depth`. Disabled read data and same-address read/write results are unspecified.
- `write_masked(addr, data, enable, mask)` expects the payload shape with one enable bit per integer leaf. For example, `UInt(8).vector(4)` uses `Bool.vector(4)`, not a flat `UInt(4)`. An unmasked write enables all leaves.
- The [FIFO example](examples/fifo.rs) accepts width and depth at runtime. Capacity is exactly `depth`, with no combinational data bypass. A full FIFO accepts a replacement on a pop, so downstream ready can affect upstream ready. Flush clears the queue at the edge. Use `skid` instead to cut the ready path.

## Reusable modules

Implement `Generator` with `NAME`, `ports` and `architecture`. `elaborate()` builds a standalone circuit. `define(parent)` builds the same RTL as a child; reuse the returned definition to instantiate it multiple times in one circuit. See [IntPath](../core/src/back/int/path.rs) and the [core verification instructions](../core/README.md).

`bundle!` declares a passive bundle and a Rust view of its fields. `ty` builds the FIRRTL type; `bind` projects a value into the named fields. The same declaration works on both sides of an instance. Field names are Rust identifiers, while widths and signal flow are checked at elaboration.

```rust
use nzea::{Circuit, Port::Input, Type::UInt, bundle};

bundle! {
    struct Operands(width: u32) {
        a as "opA": UInt(width),
        b as "opB": UInt(width),
    }
}
let c = Circuit::with_ports("Example", &[Input("in", Operands::ty(32))]);
let operands = Operands::bind(c.signal("in"));
assert_eq!((operands.a + operands.b).width(), 33);
```

`valid(bits)` creates a `valid`/`bits` bundle without backpressure. `domain.reg_enable(name, data, enable)` captures on enabled edges and otherwise holds; it does not reset the payload.

## External RTL

`c.ext_module("AddThree", "Increment", &ports, &[("WIDTH", 8), ("AMOUNT", 3)])` declares the FIRRTL symbol `AddThree` for an external Verilog module `Increment`. Pass the definition to `c.instance` as usual. Parameters currently support `u32` values. Supply the Verilog implementation separately to the simulator or synthesizer; the generator emits only the reference. See the [joint simulation](tests/external.rs).

`verify()` checks MLIR invariants. It does not replace `firtool` lowering, synthesis checks or RTL simulation. The [behavior tests](tests/behavior.rs) lower bytecode and simulate the result using Icarus Verilog.
