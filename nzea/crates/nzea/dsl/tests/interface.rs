use nzea::{
    Circuit, Generator, Interface, Port,
    Type::{Bool, UInt},
    interface, valid,
};

struct Config {
    trace: bool,
    width: u32,
}

impl Config {
    fn trace_width(&self) -> u32 {
        assert!(self.trace);
        self.width
    }
}

interface! {
    struct ForwardIo(cfg: &Config, ports: u32) {
        data: Input(UInt(ports)),
        #[when(cfg.trace)]
        trace as "dataTrace": Output(Valid(UInt(cfg.trace_width()))),
        out: Output(UInt(ports)),
    }
}

struct Forward(Config);

impl Generator for Forward {
    const NAME: &'static str = "Forward";
    type Io<'a> = ForwardIo<'a>;

    fn parameters(&self) -> (&Config, u32) {
        (&self.0, self.0.width)
    }

    fn validate_parameters(&self) {
        assert!(self.0.width > 0, "empty datapath");
    }

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        io.out.connect(io.data);
        assert_eq!(io.trace.is_some(), self.0.trace);
        if let Some(trace) = io.trace {
            trace.valid.connect(c.uint(1, 1));
            trace.bits.connect(io.data);
        }
    }
}

#[test]
fn conditional_ports_preserve_order_names_and_typed_views_on_both_sides() {
    for trace in [false, true] {
        let generator = Forward(Config { trace, width: 8 });
        let ports = generator.ports();
        assert!(matches!(ports[0], Port::Input("data", UInt(8))));
        if trace {
            assert!(matches!(&ports[1], Port::Output("dataTrace", ty) if *ty == valid(UInt(8))));
        }
        assert_eq!(ports.len(), if trace { 3 } else { 2 });
        assert!(matches!(ports.last(), Some(Port::Output("out", UInt(8)))));
        let standalone = generator.elaborate();
        assert_eq!(standalone.optional_signal("dataTrace").is_some(), trace);
        let metadata = standalone.trace();
        let fields = &metadata.modules["Forward"].signals;
        assert_eq!(fields.contains_key("dataTrace.bits"), trace);
        assert!(!fields.contains_key("trace.bits"));
        nzea_test::lower(&standalone, "Forward");

        let parent = Circuit::with_ports("Parent", &ports);
        let io = ForwardIo::bind(&parent);
        let child = generator.instantiate(&parent);
        child.data.connect(io.data);
        io.out.connect(child.out);
        assert_eq!(io.trace.is_some(), trace);
        assert_eq!(child.trace.is_some(), trace);
        if let (Some(dst), Some(src)) = (io.trace, child.trace) {
            assert_eq!(src.bits.width(), 8);
            dst.connect(src);
        }
        nzea_test::lower(&parent, "Parent");
    }
}

#[test]
fn automatic_names_skip_ports_declarations_and_explicit_instances() {
    let c = Circuit::with_ports(
        "Parent",
        &[
            Port::Input("forward", UInt(8)),
            Port::Output("out", UInt(8)),
        ],
    );
    let data = c.wire_named("forward_1", UInt(8));
    data.connect(c.signal("forward"));
    let make = |trace| Forward(Config { trace, width: 8 });
    let first = make(false).instantiate_named(&c, "forward_2");
    let second = make(true).instantiate(&c);
    first.data.connect(data);
    second.data.connect(first.out);
    c.signal("out").connect(second.out);

    let trace = c.trace();
    let instances = &trace.modules["Parent"].instances;
    assert_eq!(instances["forward_2"], "Forward");
    assert_eq!(instances["forward_3"], "Forward_1");
    assert!(
        !trace.modules["Forward"]
            .signals
            .contains_key("dataTrace.bits")
    );
    assert!(
        trace.modules["Forward_1"]
            .signals
            .contains_key("dataTrace.bits")
    );
    nzea_test::lower(&c, "Parent");
}

#[test]
fn instance_names_are_local_to_the_parent_and_definitions_span_the_design() {
    let top = Circuit::with_ports("Top", &[]);
    let generator = Forward(Config {
        trace: false,
        width: 8,
    });
    for name in ["Left", "Right"] {
        top.define(name, &generator.ports(), |c| {
            let child = generator.instantiate(c);
            child.data.connect(c.signal("data"));
            c.signal("out").connect(child.out);
        });
    }
    let trace = top.trace();
    assert_eq!(trace.modules["Left"].instances["forward"], "Forward");
    assert_eq!(trace.modules["Right"].instances["forward"], "Forward_1");
    assert!(top.verify());
}

#[test]
fn repeated_external_definitions_preserve_the_verilog_module_name() {
    let generator = Forward(Config {
        trace: false,
        width: 8,
    });
    let ports = generator.ports();
    let c = Circuit::with_ports("Parent", &ports);
    let mut data = c.signal("data");
    for name in ["first", "second"] {
        let def = c.ext_module("Cell", "ExternalBuffer", &ports, &[]);
        let child = ForwardIo::instance(&c.instance(name, &def));
        child.data.connect(data);
        data = child.out;
    }
    c.signal("out").connect(data);
    let trace = c.trace();
    let instances = &trace.modules["Parent"].instances;
    assert_eq!(instances["first"], "Cell");
    assert_eq!(instances["second"], "Cell_1");
    let dir = nzea_test::lower(&c, "Parent");
    let sv = std::fs::read_to_string(dir.path().join("design.sv")).unwrap();
    assert!(sv.contains("ExternalBuffer first ("), "{sv}");
    assert!(sv.contains("ExternalBuffer second ("), "{sv}");
}

#[test]
#[should_panic(expected = "duplicate instance fixed in Parent")]
fn explicit_instance_names_cannot_overwrite_an_existing_instance() {
    let c = Circuit::with_ports("Parent", &[]);
    let generator = Forward(Config {
        trace: false,
        width: 8,
    });
    generator.instantiate_named(&c, "fixed");
    generator.instantiate_named(&c, "fixed");
}

#[test]
#[should_panic(expected = "empty datapath")]
fn generator_validates_before_evaluating_port_types() {
    Forward(Config {
        trace: false,
        width: 0,
    })
    .ports();
}

interface! {
    struct FlagIo() {
        flag: Input(Bool),
    }
}

#[test]
fn parameterless_interfaces_take_unit() {
    let ports = <FlagIo as Interface>::ports(());
    let c = Circuit::with_ports("Flags", &ports);
    assert_eq!(FlagIo::bind(&c).flag.width(), 1);
}

#[test]
#[should_panic(expected = "unknown port flag on Wrong")]
fn missing_required_ports_fail_at_binding() {
    let wrong = Circuit::with_ports("Wrong", &[Port::Input("other", Bool)]);
    FlagIo::bind(&wrong);
}
