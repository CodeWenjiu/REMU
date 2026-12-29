use std::panic::{AssertUnwindSafe, catch_unwind};

use nzea_circt::{
    Circuit,
    Port::Input,
    ResetPolarity,
    Type::{AsyncReset, Bool, Clock, UInt},
};

fn circuit() -> Circuit {
    Circuit::with_ports(
        "Domains",
        &[
            Input("clock", Clock),
            Input("reset", Bool),
            Input("async_reset", AsyncReset),
        ],
    )
}

#[test]
fn nested_domains_restore_on_return_and_unwind() {
    let c = circuit();
    let clk = c.signal("clock");
    let outer = c.domain(clk, c.signal("reset"));
    let inner = c.domain(clk, c.signal("async_reset"));
    let guard = c.enter_domain(outer);
    assert_eq!(
        c.with_domain(inner, || c.current_domain().reset().ty()),
        AsyncReset
    );
    assert_eq!(c.current_domain().reset().ty(), UInt(1));
    let result = catch_unwind(AssertUnwindSafe(|| {
        let _inner = c.enter_domain(inner);
        panic!("abort elaboration");
    }));
    assert!(result.is_err());
    assert_eq!(c.current_domain().reset().ty(), UInt(1));
    drop(guard);
    let before = c.mlir();
    assert!(catch_unwind(AssertUnwindSafe(|| c.reg(Bool))).is_err());
    assert_eq!(c.mlir(), before);
}

#[test]
fn dropping_an_outer_guard_does_not_displace_or_revive_domains() {
    let c = circuit();
    let clk = c.signal("clock");
    let first = c.enter_domain(c.domain(clk, c.signal("reset")));
    let second = c.enter_domain(c.domain(clk, c.signal("async_reset")));
    drop(first);
    assert_eq!(c.current_domain().reset().ty(), AsyncReset);
    drop(second);
    assert!(catch_unwind(AssertUnwindSafe(|| c.current_domain())).is_err());
}

#[test]
#[should_panic(expected = "values belong to different circuits")]
fn domains_are_local_to_their_own_circuit() {
    let parent = circuit();
    let child = circuit();
    let domain = parent.domain(parent.signal("clock"), parent.signal("reset"));
    let _guard = child.enter_domain(domain);
}

#[test]
fn active_low_fanout_reuses_only_inversions_visible_in_the_domain() {
    let c = circuit();
    let d = c.domain(c.signal("clock"), c.signal("reset"));
    let _guard = c.enter_domain(d);
    assert!(!c.mlir().contains("firrtl.not"));
    c.when(d.reset(), || {
        let _ = d.reset_n();
    });
    let sink = c.wire(Bool);
    sink.connect(d.reset_n());
    c.wire(Bool).connect(c.current_domain().reset_n());
    assert_eq!(c.mlir().matches("firrtl.not").count(), 2);
    assert!(c.verify());
}

#[test]
#[should_panic(expected = "value escaped its conditional block")]
fn a_guard_cannot_extend_a_conditional_signals_scope() {
    let c = circuit();
    let mut guard = None;
    c.when(c.signal("reset"), || {
        let reset = !c.signal("reset");
        guard = Some(c.enter_domain(c.domain(c.signal("clock"), reset)));
    });
    c.reg_init(c.uint(0, 1));
}

#[test]
#[should_panic(expected = "active-low reset requires a Bool")]
fn an_async_reset_cannot_be_inverted_implicitly() {
    let c = circuit();
    c.domain_with_polarity(
        c.signal("clock"),
        c.signal("async_reset"),
        ResetPolarity::ActiveLow,
    );
}
