use nzea::{
    Circuit, Generator, Interface, Port, ResetPolarity,
    Type::{AsyncReset, Bool, Clock},
    interface, link,
};
use nzea_test::{lower, simulate};

interface! {
    struct SampleIo() {
        #[clock]
        clk as "sampleClock": Input(Clock),
        #[reset(active_low)]
        clear_n as "clearN": Input(Bool),
        data: Input(Bool),
        out: Output(Bool),
    }
}

struct Sample;

impl Generator for Sample {
    const NAME: &'static str = "Sample";
    type Io<'a> = SampleIo<'a>;

    fn parameters(&self) {}

    #[nzea::named]
    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let value = c.reg_init(io.data.zero());
        value.connect(io.data);
        io.out.connect(value);
    }
}

interface! {
    struct PairIo() {
        #[clock]
        clock: Input(Clock),
        #[reset(active_high)]
        reset: Input(Bool),
        alt_clock: Input(Clock),
        alt_reset_n: Input(Bool),
        data: Input(Bool),
        primary: Output(Bool),
        secondary: Output(Bool),
    }
}

struct Pair;

impl Generator for Pair {
    const NAME: &'static str = "Pair";
    type Io<'a> = PairIo<'a>;

    fn parameters(&self) {}

    fn architecture<'a>(&self, c: &'a Circuit, io: Self::Io<'a>) {
        let alt = c.domain_with_polarity(io.alt_clock, io.alt_reset_n, ResetPolarity::ActiveLow);
        let secondary = c.with_domain(alt, || Sample.instantiate(c));
        let primary = Sample.instantiate(c);
        primary.data.connect(io.data);
        secondary.data.connect(io.data);
        io.primary.connect(primary.out);
        io.secondary.connect(secondary.out);
    }
}

#[test]
fn nested_instances_follow_the_selected_clock_and_reset_polarity() {
    let c = Pair.elaborate();
    let trace = c.trace();
    let instances = &trace.modules["Pair"].instances;
    assert_eq!(instances["sample"], "Sample");
    assert_eq!(instances["sample_1"], "Sample_1");
    check_pair(&c);
}

#[test]
fn shared_definition_uses_the_domain_of_each_instance() {
    let c = Circuit::with_ports("Pair", &PairIo::ports());
    {
        let (io, _guard) = PairIo::bind_in_domain(&c);
        let def = Sample.define(&c);
        let alt = c.domain_with_polarity(io.alt_clock, io.alt_reset_n, ResetPolarity::ActiveLow);
        let secondary = c.with_domain(alt, || SampleIo::instantiate_named(&c, "second", &def));
        let primary = SampleIo::instantiate_named(&c, "first", &def);
        link! {
            primary.data := io.data;
            secondary.data := io.data;
            io.primary := primary.out;
            io.secondary := secondary.out;
        }
    }
    let trace = c.trace();
    let instances = &trace.modules["Pair"].instances;
    assert_eq!(instances["first"], "Sample");
    assert_eq!(instances["second"], "Sample");
    check_pair(&c);
}

fn check_pair(c: &Circuit) {
    simulate(
        c,
        "Pair",
        r#"
module tb;
  reg clock = 0, reset = 1, alt_clock = 0, alt_reset_n = 0, data = 1;
  wire primary, secondary;
  Pair dut(.*);
  task tick(input bit alt, input [1:0] expected);
    begin
      #1;
      if (alt) alt_clock = 1; else clock = 1;
      #1; clock = 0; alt_clock = 0;
      if ({primary, secondary} !== expected)
        $fatal(1, "expected %b, got %b", expected, {primary, secondary});
    end
  endtask
  initial begin
    #1; clock = 1; alt_clock = 1;
    #1; clock = 0; alt_clock = 0;
    if ({primary, secondary} !== 2'b00) $fatal(1, "reset");
    reset = 0; alt_reset_n = 1;
    tick(1, 2'b01);
    tick(0, 2'b11);
    reset = 1; alt_reset_n = 0;
    tick(0, 2'b01);
    tick(1, 2'b00);
    $display("BEHAVIOR_PASS domains");
    $finish;
  end
endmodule
"#,
    );
}

#[test]
#[nzea::named]
fn custom_builders_have_a_local_domain_and_raw_instances_stay_manual() {
    let c = Circuit::with_ports("Manual", &SampleIo::ports());
    let io = SampleIo::bind(&c);
    let def = Sample.define_with(&c, |child, ports| {
        let held = child.reg_enable(ports.data, ports.clear_n);
        let delayed = child.reg(Bool);
        delayed.connect(held);
        ports.out.connect(delayed);
    });
    let child = SampleIo::instance(&c.instance("child", &def));
    child.clk.connect(io.clk);
    child.clear_n.connect(io.clear_n);
    child.data.connect(io.data);
    io.out.connect(child.out);
    lower(&c, "Manual");
}

#[test]
#[should_panic(expected = "no active clock domain")]
fn matching_port_names_do_not_select_a_domain() {
    let c = Circuit::with_ports("Parent", &PairIo::ports());
    Sample.instantiate(&c);
}

#[test]
#[should_panic(expected = "incompatible reset types")]
fn implicit_connections_cannot_change_the_reset_kind() {
    let c = Circuit::with_ports(
        "Parent",
        &[
            Port::Input("clock", Clock),
            Port::Input("reset", AsyncReset),
        ],
    );
    let _guard = c.enter_domain(c.domain(c.signal("clock"), c.signal("reset")));
    Sample.instantiate_named(&c, "child");
}
