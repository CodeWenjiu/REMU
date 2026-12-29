use nzea::{
    Circuit,
    Port::{Input, Output},
    Type::UInt,
    when,
};

#[test]
fn priority_nested_fallback_and_independent_writes() {
    let c = Circuit::with_ports(
        "Conditional",
        &[
            Input("sel", UInt(3)),
            Output("first", UInt(3)),
            Output("last", UInt(3)),
        ],
    );
    let sel = c.signal("sel");
    let first = c.signal("first");
    let last = c.signal("last");
    when! {
        sel.bit(0) => {
            when! {
                sel.bit(2) => first.connect(sel.uint_like(5)),
                _ => first.connect(sel.one()),
            }
        }
        sel.bit(1) => first.connect(sel.uint_like(2)),
        sel.bit(2) => first.connect(sel.uint_like(4)),
        _ => first.connect(sel.zero()),
    }
    last.connect(sel.zero());
    when!(sel.bit(0) => last.connect(sel.one()));
    when!(sel.bit(1) => last.connect(sel.uint_like(2)));
    when!(sel.bit(2) => last.connect(sel.uint_like(4)));
    nzea_test::simulate(
        &c,
        "Conditional",
        r#"
module tb;
    reg [2:0] sel;
    wire [2:0] first, last;
    Conditional dut(.*);
    initial begin
        for (integer i = 0; i < 8; i++) begin
            sel = i;
            #1;
            if (first !== (sel[0] ? (sel[2] ? 5 : 1) : sel[1] ? 2 : sel[2] ? 4 : 0))
                $fatal(1, "first=%d sel=%b", first, sel);
            if (last !== (sel[2] ? 4 : sel[1] ? 2 : sel[0] ? 1 : 0))
                $fatal(1, "last=%d sel=%b", last, sel);
        end
        $display("BEHAVIOR_PASS when");
        $finish;
    end
endmodule
"#,
    );
}

#[test]
fn conditions_and_bodies_elaborate_once_in_source_order() {
    let c = Circuit::with_ports("Order", &[Input("x", UInt(2)), Output("y", UInt(2))]);
    let x = c.signal("x");
    let y = c.signal("y");
    let mut events = Vec::new();
    nzea::when! {
        { events.push(1); x.bit(0) } => {
            events.push(2);
            y.connect(x);
        },
        { events.push(3); x.bit(1) } => {
            events.push(4);
            y.connect(!x);
        }
        _ => {
            events.push(5);
            y.connect(x.zero());
        }
    }
    assert_eq!(events, [1, 2, 3, 4, 5]);
    assert!(c.verify());
}

#[test]
fn macro_and_closure_chains_emit_the_same_firrtl() {
    let build = |use_macro| {
        let c = Circuit::with_ports("Select", &[Input("x", UInt(4)), Output("y", UInt(4))]);
        let x = c.signal("x");
        let y = c.signal("y");
        if use_macro {
            when! {
                x.bit(0) => y.connect(x),
                x.eq_uint(2) => y.connect(!x),
                x.bit(2) & x.bit(3) => y.connect(x.uint_like(3)),
                _ => y.connect(x.zero())
            }
        } else {
            when(x.bit(0), || y.connect(x))
                .elsewhen(x.eq_uint(2), || y.connect(!x))
                .elsewhen(x.bit(2) & x.bit(3), || y.connect(x.uint_like(3)))
                .otherwise(|| y.connect(x.zero()));
        }
        assert!(c.verify());
        c.mlir()
    };
    assert_eq!(build(true), build(false));
}
