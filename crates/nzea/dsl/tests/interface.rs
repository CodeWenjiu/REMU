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
        nzea_test::lower(&standalone, "Forward");

        let parent = Circuit::with_ports("Parent", &ports);
        let io = ForwardIo::bind(&parent);
        let child = generator.instantiate(&parent, "child");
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
