use std::panic::{AssertUnwindSafe, catch_unwind};

use nzea_circt::{
    Circuit, Field,
    Port::*,
    Type::{self, *},
    when,
};

#[test]
fn inferred_widths_and_signedness() {
    let c = Circuit::with_ports(
        "Types",
        &[
            Input("a", UInt(8)),
            Input("b", UInt(4)),
            Input("reset", Reset),
        ],
    );
    let a = c.signal("a");
    let b = c.signal("b");
    assert_eq!(c.signal("reset").ty(), Reset);
    assert_eq!((a + b).ty(), UInt(9));
    assert_eq!((a * b).ty(), UInt(12));
    assert_eq!((a / b).ty(), UInt(8));
    assert_eq!((a % b).ty(), UInt(4));
    assert_eq!((-a).ty(), SInt(9));
    assert_eq!((a << b).ty(), UInt(23));
    assert_eq!((a.as_sint() << b).ty(), SInt(23));
    assert_eq!((a >> b).ty(), UInt(8));
    assert_eq!((a.as_sint() >> b).ty(), SInt(8));
    assert_eq!(a.shl_fixed(b).ty(), UInt(8));
    assert_eq!(a.as_sint().shl_fixed(b).ty(), SInt(8));
    assert_eq!(a.pad(4).ty(), UInt(8));
    assert_eq!(a.pad(16).ty(), UInt(16));
    assert_eq!(a.as_sint().pad(16).ty(), SInt(16));
    assert_eq!(a.as_sint().ty(), SInt(8));
    assert_eq!(a.bit(1).mux(a, b).ty(), UInt(8));
    for flag in [
        a.neq(b),
        a.gt(b),
        a.geq(b),
        a.leq(b),
        a.and_reduce(),
        b.or_reduce(),
        b.xor_reduce(),
    ] {
        assert_eq!(flag.ty(), UInt(1));
    }
    assert_eq!(c.uint(u64::MAX, 64).ty(), UInt(64));
    assert_eq!(c.uint(u64::MAX, 80).ty(), UInt(80));
    assert!(
        c.mlir()
            .contains("firrtl.constant 18446744073709551615 : !firrtl.const.uint<80>")
    );
    let literal = c.uint(6, 4);
    assert_eq!(a.bit(0).mux(literal, a).ty(), UInt(8));
    assert_eq!(a.bit(0).mux(a, literal).ty(), UInt(8));
    assert_eq!(c.sint(i64::MIN, 64).ty(), SInt(64));
    assert!(c.verify());
}

#[test]
fn literals_inherit_the_operand_type_and_scope() {
    let c = Circuit::with_ports(
        "Literals",
        &[
            Input("x", UInt(80)),
            Input("s", SInt(7)),
            Input("flag", Bool),
        ],
    );
    let x = c.signal("x");
    let s = c.signal("s");
    let flag = c.signal("flag");
    assert!(std::ptr::eq(x.circuit(), &c));
    assert_eq!(x.zero().ty(), UInt(80));
    assert_eq!(x.uint_like(u64::MAX).ty(), UInt(80));
    assert_eq!(s.zero().ty(), SInt(7));
    assert_eq!(s.one().ty(), SInt(7));
    assert_eq!(flag.one().ty(), UInt(1));
    for cmp in [
        x.eq_uint(0),
        x.neq_uint(1),
        x.lt_uint(2),
        x.leq_uint(3),
        x.gt_uint(4),
        x.geq_uint(5),
    ] {
        assert_eq!(cmp.ty(), UInt(1));
    }
    let mut local = None;
    when(flag, || local = Some(flag.zero()));
    let escaped = local.unwrap();
    let before = c.mlir();
    assert!(catch_unwind(AssertUnwindSafe(|| escaped.zero())).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| escaped.eq_uint(1))).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| when(escaped, || {}))).is_err());
    assert_eq!(before, c.mlir());
    assert!(c.verify());
}

#[test]
fn domain_preserves_the_reset_signal_type() {
    let c = Circuit::with_ports(
        "Domains",
        &[
            Input("clk", Clock),
            Input("rst", Bool),
            Input("abstract", Reset),
        ],
    );
    let clk = c.signal("clk");
    let rst = c.signal("rst");
    let sync = c.domain(clk, rst);
    let async_domain = c.domain(clk, rst.as_async_reset());
    assert_eq!(sync.reset().ty(), UInt(1));
    assert_eq!(async_domain.reset().ty(), AsyncReset);
    assert_eq!(c.domain(clk, c.signal("abstract")).reset().ty(), Reset);
    let before = c.mlir();
    assert!(catch_unwind(AssertUnwindSafe(|| when(async_domain.reset(), || {}))).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| clk.zero())).is_err());
    assert_eq!(before, c.mlir());
    assert!(c.verify());
}

#[test]
fn nested_aggregate_keeps_field_directions() {
    let t = Bundle(vec![
        Field::aligned("data", SInt(5).vector(3)),
        Field::flipped("ready", UInt(1)),
    ]);
    let c = Circuit::with_ports("Bundle", &[Input("bus", t.clone())]);
    let bus = c.signal("bus");
    assert_eq!(bus.ty(), t);
    assert_eq!(bus.width(), 16);
    assert!(catch_unwind(AssertUnwindSafe(|| bus.zero())).is_err());
    let before = c.mlir();
    assert!(bus.optional_field("missing").is_none());
    assert!(catch_unwind(AssertUnwindSafe(|| bus.field("missing"))).is_err());
    assert_eq!(before, c.mlir());
    bus.field("ready").connect(c.uint(1, 1));
    assert_eq!(bus.field("data").index(1).ty(), SInt(5));
    assert!(c.verify());
}

#[test]
fn bad_connections_are_rejected_before_emission() {
    let c = Circuit::with_ports(
        "Checked",
        &[
            Input("a", UInt(8)),
            Output("y", UInt(8)),
            Input("s", SInt(8)),
        ],
    );
    let a = c.signal("a");
    let s = c.signal("s");
    let y = c.signal("y");
    let small = c.uint(1, 1);
    let signed_bit = small.as_sint();
    let wide = c.uint(0, 32);
    let bad: &[&dyn Fn()] = &[
        &|| a.connect(a),
        &|| y.connect(s),
        &|| y.connect(small),
        &|| {
            let _ = a + s;
        },
        &|| {
            let _ = a << wide;
        },
        &|| {
            let _ = a >> s;
        },
        &|| {
            a.shl_fixed(s);
        },
        &|| {
            a.bits(8, 0);
        },
        &|| {
            small.mux(a, s);
        },
        &|| {
            a.index(1);
        },
        &|| {
            c.sint(-9, 4);
        },
        &|| {
            c.uint(16, 4);
        },
        &|| {
            a.eq_uint(256);
        },
        &|| {
            s.eq_uint(0);
        },
        &|| {
            signed_bit.one();
        },
        &|| {
            c.when(a, || {});
        },
        &|| {
            c.reg_with_clock(UInt(8), small);
        },
        &|| {
            c.domain(small, small).reg_init(a);
        },
    ];
    let before = c.mlir();
    for (i, case) in bad.iter().enumerate() {
        assert!(catch_unwind(AssertUnwindSafe(*case)).is_err(), "case {i}");
    }
    assert_eq!(before, c.mlir());
    y.connect(a);
    assert!(c.verify());
}

#[test]
fn nodes_preserve_type_and_reject_invalid_uses() {
    let c = Circuit::with_ports(
        "Nodes",
        &[
            Input(
                "bus",
                Bundle(vec![
                    Field::flipped("ready", Bool),
                    Field::aligned("bits", UInt(8)),
                ]),
            ),
            Input("sel", Bool),
        ],
    );
    let bus = c.signal("bus");
    let bits = bus.field("bits");
    let named = bits.node("payload");
    let constant = c.sint(-2, 4).node("negative");
    assert_eq!(named.ty(), UInt(8));
    assert_eq!(constant.ty(), SInt(4));
    let mut escaped = None;
    c.when(c.signal("sel"), || escaped = Some(bits.node("local")));
    let before = c.mlir();
    let invalid: &[&dyn Fn()] = &[
        &|| {
            bus.node("invalid");
        },
        &|| named.connect(bits),
        &|| {
            escaped.unwrap().dont_touch("outside");
        },
        &|| {
            bits.node_with_attributes("bad", &[("", None)]);
        },
    ];
    for &bad in invalid {
        assert!(catch_unwind(AssertUnwindSafe(bad)).is_err());
    }
    assert_eq!(before, c.mlir());
    assert!(c.verify());
}

#[test]
fn chained_conditions_dominate_the_outer_when() {
    let c = Circuit::with_ports("Select", &[Input("a", UInt(4)), Output("y", UInt(4))]);
    let a = c.signal("a");
    let y = c.signal("y");
    when(a.bit(0), || y.connect(a))
        .elsewhen(a.eq_uint(2), || y.connect(!a))
        .elsewhen(a.bit(2) & a.bit(3), || y.connect(a.uint_like(3)))
        .otherwise(|| y.connect(a.zero()));
    assert!(c.verify());
}

#[test]
#[should_panic(expected = "cannot extend a when chain")]
fn delayed_otherwise_cannot_reorder_connects() {
    let c = Circuit::with_ports("Priority", &[Input("a", Bool), Output("y", Bool)]);
    let a = c.signal("a");
    let y = c.signal("y");
    let chain = c.when(a, || y.connect(a));
    y.connect(!a);
    chain.otherwise(|| y.connect(a));
}

#[test]
fn scope_is_restored_after_unwinding() {
    let c = Circuit::with_ports("Scopes", &[Input("sel", Bool), Output("y", UInt(4))]);
    let mut escaped = None;
    let failed = catch_unwind(AssertUnwindSafe(|| {
        c.when(c.signal("sel"), || {
            escaped = Some(c.uint(1, 4));
            panic!("interrupted");
        });
    }));
    assert!(failed.is_err());
    let y = c.signal("y");
    assert!(catch_unwind(AssertUnwindSafe(|| y.connect(escaped.unwrap()))).is_err());
    y.connect(c.uint(2, 4));
    assert!(c.verify());
}

#[test]
#[should_panic(expected = "different circuit")]
fn reject_foreign_definition() {
    let a = Circuit::new("A", &[]);
    let b = Circuit::new("B", &[]);
    let def = a.define("Sub", &[Input("x", Type::Bool)], |_| {});
    b.instance("sub", &def);
}
