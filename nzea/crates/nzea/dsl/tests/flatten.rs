use nzea::{
    Circuit, Port,
    Type::{Bool, UInt},
    bundle, interface,
};
use std::panic::{AssertUnwindSafe, catch_unwind};

bundle! {
    struct Payload() {
        data: UInt(8),
    }
}

bundle! {
    struct Link(width: Option<u32>) {
        request as "req": Decoupled(Payload()),
        response as "resp": Flipped(Decoupled(Payload())),
        #[when(width.is_some())]
        echo: Flipped(UInt(width.unwrap())),
    }
}

interface! {
    struct SourceIo(width: Option<u32>) {
        input: Input(Link(width)),
        #[flatten]
        output: Output(Link(width)),
    }
}

interface! {
    struct TargetIo(width: Option<u32>) {
        #[flatten]
        input: Input(Link(width)),
    }
}

interface! {
    struct TopIo(width: Option<u32>) {
        input: Input(Link(width)),
    }
}

#[test]
fn flat_ports_preserve_aliases_and_reverse_only_the_outer_direction() {
    for width in [None, Some(8)] {
        let source = SourceIo::ports(width);
        let target = TargetIo::ports(width);
        assert_eq!(source.len(), 3 + usize::from(width.is_some()));
        assert_eq!(target.len(), source.len() - 1);
        assert!(
            matches!(&source[1], Port::Output("req", ty) if *ty == nzea::decoupled(Payload::ty()))
        );
        assert!(
            matches!(&source[2], Port::Input("resp", ty) if *ty == nzea::decoupled(Payload::ty()))
        );
        assert!(matches!(&target[0], Port::Input("req", _)));
        assert!(matches!(&target[1], Port::Output("resp", _)));
        if width.is_some() {
            assert!(matches!(source[3], Port::Input("echo", UInt(8))));
            assert!(matches!(target[2], Port::Output("echo", UInt(8))));
        }
        let c = Circuit::with_ports("Top", &TopIo::ports(width));
        let initiator = c.define("Initiator", &source, |m| {
            let io = SourceIo::bind(m);
            io.output.connect(*io.input);
        });
        let responder = c.define("Responder", &target, |m| {
            let input = TargetIo::bind(m).input;
            input.request.ready.connect(input.response.ready);
            input.response.valid.connect(input.request.valid);
            input.response.bits.connect(input.request.bits);
            if let Some(echo) = input.echo {
                echo.connect(!input.request.bits.data);
            }
        });
        let io = TopIo::bind(&c);
        let src = SourceIo::instance(&c.instance("src", &initiator));
        let dst = TargetIo::instance(&c.instance("dst", &responder));
        src.input.connect(io.input);
        dst.input.connect(src.output);
        assert_eq!(src.output.echo.is_some(), width.is_some());
        assert_eq!(dst.input.echo.is_some(), width.is_some());
        let trace = c.trace();
        let module = &trace.modules["Responder"];
        assert!(module.channels.contains_key("req"));
        assert!(module.channels.contains_key("resp"));
        assert_eq!(module.signals["req.bits.data"].rtl, "req_bits_data");
        assert_eq!(module.signals.contains_key("echo"), width.is_some());
        assert!(!module.signals.keys().any(|name| name.starts_with("input.")));
        if width.is_none() {
            nzea_test::lower(&c, "Top");
            continue;
        }
        nzea_test::simulate(
            &c,
            "Top",
            r#"
module tb;
  reg input_req_valid, input_resp_ready;
  reg [7:0] input_req_bits_data;
  wire input_req_ready, input_resp_valid;
  wire [7:0] input_resp_bits_data, input_echo;
  Top dut(.*);
  initial begin
    for (integer i = 0; i < 4; i++) begin
      {input_req_valid, input_resp_ready} = i;
      input_req_bits_data = 8'h5a + i;
      #1;
      if (input_req_ready !== input_resp_ready || input_resp_valid !== input_req_valid)
        $fatal(1, "handshake");
      if (input_resp_bits_data !== input_req_bits_data || input_echo !== ~input_req_bits_data)
        $fatal(1, "payload");
    end
    $display("BEHAVIOR_PASS flat");
    $finish;
  end
endmodule
"#,
        );
    }
}

#[test]
fn incompatible_flat_connections_emit_no_partial_wiring() {
    for width in [None, Some(4)] {
        let c = Circuit::with_ports("Parent", &TargetIo::ports(Some(8)));
        let child = c.ext_module("Child", "Child", &TargetIo::ports(width), &[]);
        let io = TargetIo::bind(&c);
        let target = TargetIo::instance(&c.instance("child", &child));
        let before = c.mlir();
        assert!(catch_unwind(AssertUnwindSafe(|| target.input.connect(io.input))).is_err());
        assert_eq!(before, c.mlir());
    }
}

#[test]
#[should_panic(expected = "duplicate interface port name echo")]
fn disabled_bundle_fields_cannot_bind_an_unrelated_port() {
    interface! {
        struct ConflictingIo() {
            #[flatten]
            link: Input(Link(None)),
            echo: Output(Bool),
        }
    }
    ConflictingIo::ports();
}
