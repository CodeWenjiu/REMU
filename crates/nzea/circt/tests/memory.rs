use std::panic::{AssertUnwindSafe, catch_unwind};

use nzea_circt::{
    Circuit, Field,
    Port::Input,
    Type::{Bool, Bundle, Clock, UInt},
};

#[test]
fn invalid_memory_parameters_fail_before_emission() {
    let c = Circuit::with_ports("Ram", &[Input("clk", Clock), Input("rst", Bool)]);
    let d = c.domain(c.signal("clk"), c.signal("rst"));
    let before = c.mlir();
    for (depth, ty) in [
        (0, UInt(8)),
        (3, UInt(0)),
        (4, UInt(8).vector(0)),
        (8, Bundle(vec![Field::flipped("x", Bool)])),
        (4, Clock),
    ] {
        assert!(catch_unwind(AssertUnwindSafe(|| d.sync_read_mem("bad", depth, ty))).is_err());
    }
    assert_eq!(before, c.mlir());
}

#[test]
#[should_panic(expected = "use the read enable")]
fn reject_conditionally_bound_port() {
    let c = Circuit::with_ports("Ram", &[Input("clk", Clock), Input("rst", Bool)]);
    let d = c.domain(c.signal("clk"), c.signal("rst"));
    let ram = d.sync_read_mem("bad", 2, UInt(8));
    let en = c.uint(1, 1);
    c.when(en, || {
        ram.reader.read(en, en);
    });
}

#[test]
#[should_panic(expected = "connection type mismatch")]
fn reject_truncated_address() {
    let c = Circuit::with_ports("Ram", &[Input("clk", Clock), Input("rst", Bool)]);
    let d = c.domain(c.signal("clk"), c.signal("rst"));
    let ram = d.sync_read_mem("bad", 5, UInt(8));
    ram.reader.read(c.uint(0, 2), c.uint(1, 1));
}

#[test]
#[should_panic(expected = "connection type mismatch")]
fn reject_flat_mask_on_vector() {
    let c = Circuit::with_ports("Ram", &[Input("clk", Clock), Input("rst", Bool)]);
    let d = c.domain(c.signal("clk"), c.signal("rst"));
    let data = c.wire("bytes", UInt(8).vector(2));
    let ram = d.sync_read_mem("bad", 2, data.ty());
    ram.writer
        .write_masked(c.uint(0, 1), data, c.uint(1, 1), c.uint(3, 2));
}
