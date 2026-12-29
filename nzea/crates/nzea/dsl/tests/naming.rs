use std::panic::{AssertUnwindSafe, catch_unwind};

use nzea::{
    Circuit, Domain,
    Port::{Input, Output},
    Type::{Bool, Clock},
    Value, bundle, hw_enum, interface,
};

fn circuit() -> Circuit {
    Circuit::with_ports(
        "Pipeline",
        &[
            Input("clock", Clock),
            Input("reset", Bool),
            Input("data", Bool),
            Output("out", Bool),
        ],
    )
}

fn domain(c: &Circuit) -> Domain<'_> {
    c.domain(c.signal("clock"), c.signal("reset"))
}

#[test]
fn unnamed_declarations_work_without_an_attribute() {
    let c = circuit();
    let d = domain(&c);
    let _guard = c.enter_domain(d);
    let wire = c.wire(Bool);
    wire.connect(c.signal("data"));
    let first = d.reg(Bool);
    first.connect(wire);
    let second = c.reg_init(wire.zero());
    second.connect(first);
    c.signal("out").connect(c.reg_enable(second, wire));
    let trace = c.trace();
    let signals = &trace.modules["Pipeline"].signals;
    for name in ["reg_1", "reg_2", "reg_3"] {
        assert_eq!(signals[name].rtl, name);
    }
    assert_eq!(c.unique_signal_name("wire"), "wire_2");
    nzea_test::lower(&c, "Pipeline");
}

#[test]
#[nzea::named]
fn locals_share_a_namespace_with_ports_wires_and_instances() {
    let c = circuit();
    let child = c.define("Child", &[], |_| {});
    c.instance("delay", &child);
    let d = domain(&c);
    let _guard = c.enter_domain(d);
    let data = c.wire(Bool);
    data.connect(c.signal("data"));
    let data: Value<'_> = c.reg_enable(data, !d.reset());
    let delay = c.reg_with_clock(Bool, d.clock());
    delay.connect(data);
    let r#type = d.reg_init(data.zero());
    r#type.connect(delay);
    let mut last = r#type;
    for _ in 0..2 {
        let stage = d.reg(Bool);
        stage.connect(last);
        last = stage;
    }
    c.signal("out").connect(last);
    let trace = c.trace();
    let signals = &trace.modules["Pipeline"].signals;
    for name in ["data_2", "delay_1", "type_1", "stage", "stage_1"] {
        assert_eq!(signals[name].rtl, name);
    }
    let dir = nzea_test::lower(&c, "Pipeline");
    let rtl = std::fs::read_to_string(dir.path().join("design.sv")).unwrap();
    for name in ["data_2", "delay_1", "type_1", "stage_1"] {
        assert!(rtl.contains(name), "{name} missing from {rtl}");
    }
}

bundle! {
    struct Entry() {
        valid: Bool,
    }
}

hw_enum! {
    enum State { Idle, Busy }
}

interface! {
    struct LinkIo() {
        input as "rx": Input(Entry()),
        output as "tx": Output(Entry()),
    }
}

#[test]
fn inferred_scopes_follow_module_and_instance_ports_through_fields() {
    let ports = LinkIo::ports();
    let c = Circuit::with_ports("Top", &ports);
    let io = LinkIo::bind(&c);
    let child = c.define("Relay", &ports, |child| {
        let io = LinkIo::bind(child);
        io.output.connect(io.input);
    });
    let relay = LinkIo::instance(&c.instance("relay", &child));
    relay.input.connect(io.input);
    io.output.connect(relay.output);
    let _outer = c.name_scope("stage");
    {
        let _scope = c.name_scope_for(io.input);
        assert_eq!(c.unique_signal_name("held"), "stage_rx_held");
    }
    {
        let _scope = c.name_scope_for(relay.output.valid);
        assert_eq!(c.unique_signal_name("held"), "stage_tx_held");
    }
    assert!(c.name_scope_for(!io.input.valid).is_none());
    assert_eq!(c.unique_signal_name("held"), "stage_held");
    assert!(c.verify());
}

#[test]
#[nzea::named]
fn inferred_scopes_follow_local_declarations_and_vector_projections() {
    let c = circuit();
    let d = domain(&c);
    let data = c.signal("data");
    let lanes = c.wire(Entry::ty().vector(2));
    let current = Entry::view(lanes.index(0));
    current.valid.connect(data);
    Entry::view(lanes.index(1)).valid.connect(!data);
    let selected = Entry::view(lanes.at(data));
    let valid = d.reg_next(selected.valid);
    let delayed = d.reg_next_init(data.zero(), valid);
    let output = delayed.node("result");
    c.signal("out").connect(output);
    for (value, prefix) in [
        (current.valid, "lanes"),
        (selected.valid, "lanes"),
        (valid, "valid"),
        (delayed, "delayed"),
        (output, "result"),
    ] {
        let _scope = c.name_scope_for(value);
        assert_eq!(c.unique_signal_name("held"), format!("{prefix}_held"));
    }
    assert!(c.verify());
}

#[test]
#[nzea::named]
fn flattened_bundle_leaves_and_scalar_signals_do_not_alias() {
    let c = circuit();
    let d = domain(&c);
    let entry = Entry::view(d.reg(Entry::ty()));
    entry.valid.connect(c.signal("data"));
    let entry_valid = d.reg_next(entry.valid);
    let saved_valid = d.reg_next(entry_valid);
    let saved = Entry::view(d.reg_next(entry.value()));
    c.signal("out").connect(saved_valid & saved.valid);
    let trace = c.trace();
    let signals = &trace.modules["Pipeline"].signals;
    assert_eq!(signals["entry.valid"].rtl, "entry_valid");
    assert_eq!(signals["entry_valid_1"].rtl, "entry_valid_1");
    assert_eq!(signals["saved_valid"].rtl, "saved_valid");
    assert_eq!(signals["saved_1.valid"].rtl, "saved_1_valid");
    nzea_test::lower(&c, "Pipeline");
}

#[test]
#[nzea::named]
fn scoped_names_follow_typed_views_and_enum_traces_but_leave_explicit_names_alone() {
    let c = circuit();
    let d = domain(&c);
    let outer = c.name_scope("rx");
    c.with_name_scope("fifo", || {
        let entry = Entry::view(d.reg(Entry::ty()));
        entry.valid.connect(c.signal("data"));
        let state = State::reg_init(d, State::Idle);
        state.connect(state.variant(State::Busy));
        let fixed = d.reg_init_named("debug_busy", d.reset().zero());
        fixed.connect(state.is(State::Busy) & entry.valid);
        c.signal("out").connect(fixed);
    });
    assert_eq!(c.unique_signal_name("state"), "rx_state");
    drop(outer);
    let signals = &c.trace().modules["Pipeline"].signals;
    assert_eq!(signals["rx_fifo_entry.valid"].rtl, "rx_fifo_entry_valid");
    assert_eq!(signals["rx_fifo_state"].enum_name.as_deref(), Some("State"));
    assert_eq!(signals["debug_busy"].rtl, "debug_busy");
    nzea_test::lower(&c, "Pipeline");
}

#[test]
fn scopes_are_local_and_restore_on_unwind_and_out_of_order_drop() {
    let c = circuit();
    let outer = c.name_scope("outer");
    let inner = c.name_scope("inner");
    drop(outer);
    let result = catch_unwind(AssertUnwindSafe(|| {
        c.with_name_scope("aborted", || panic!("abort"));
    }));
    assert!(result.is_err());
    assert_eq!(c.unique_signal_name("flag"), "inner_flag");
    c.define("Child", &[], |child| {
        assert_eq!(child.unique_signal_name("flag"), "flag");
    });
    drop(inner);
    assert_eq!(c.unique_signal_name("flag"), "flag");
}

#[test]
#[nzea::named]
fn receiver_and_arguments_run_once_before_the_name_is_allocated() {
    let c = circuit();
    let mut events = Vec::new();
    let held = {
        events.push("receiver");
        domain(&c)
    }
    .reg_init({
        events.push("argument");
        let held = c.wire(Bool);
        held.connect(c.signal("data"));
        held.zero()
    });
    held.connect(c.signal("data"));
    c.signal("out").connect(held);
    assert_eq!(events, ["receiver", "argument"]);
    assert!(c.trace().modules["Pipeline"].signals.contains_key("held_1"));
}

#[test]
#[nzea::named]
fn arrays_collections_and_struct_fields_use_their_binding_names() {
    struct Pipeline<'a> {
        saved: Value<'a>,
        pending: [Value<'a>; 2],
    }

    let c = circuit();
    let d = domain(&c);
    let _guard = c.enter_domain(d);
    let data = c.signal("data");
    let state = Pipeline {
        saved: c.reg_next(data),
        pending: std::array::from_fn(|_| d.reg_next_init(data.zero(), data)),
    };
    let delayed: Vec<_> = state.pending.into_iter().map(|v| c.reg_next(v)).collect();
    c.signal("out")
        .connect(state.saved | delayed[0] | delayed[1]);
    let trace = c.trace();
    let signals = &trace.modules["Pipeline"].signals;
    for name in ["saved", "pending", "pending_1", "delayed", "delayed_1"] {
        assert_eq!(signals[name].rtl, name);
    }
    assert!(c.verify());
}

#[test]
fn duplicate_explicit_names_cannot_overwrite_trace_metadata() {
    let c = circuit();
    let d = domain(&c);
    let state = State::reg_init_named(d, "state", State::Idle);
    state.connect(state.variant(State::Busy));
    let before = c.trace();
    assert!(catch_unwind(AssertUnwindSafe(|| d.reg_named("state", Bool))).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| c.wire_named("data", Bool))).is_err());
    assert_eq!(c.trace(), before);
}
