use std::cell::RefCell;

use nzea::{
    Adapter, Circuit, Endpoint, Endpoints,
    Port::{Input, Output},
    Type::UInt,
    Value, link,
};

struct Invert;
struct Mask(u64);

impl<'a> Adapter<Value<'a>> for Invert {
    fn adapt(self, input: Value<'a>, _: &Endpoints<Value<'a>>) -> Value<'a> {
        !input
    }
}

impl<'a> Adapter<Value<'a>> for Mask {
    fn adapt(self, input: Value<'a>, ends: &Endpoints<Value<'a>>) -> Value<'a> {
        assert_eq!(ends.source.root_name(), Some("data"));
        assert_eq!(ends.target.root_name(), Some("result"));
        input & input.uint_like(self.0)
    }
}

#[test]
fn expressions_run_once_and_both_spellings_build_the_same_chain() {
    let build = |use_macro| {
        let c = Circuit::with_ports(
            "Pipeline",
            &[
                Input("data", UInt(8)),
                Output("result", UInt(8)),
                Output("copy", UInt(8)),
            ],
        );
        let events = RefCell::new(Vec::new());
        let port = |name| {
            events.borrow_mut().push(name);
            c.signal(name)
        };
        let mask = || {
            events.borrow_mut().push("mask");
            Mask(0x0f)
        };
        if use_macro {
            link! {
                port("result") := mask() := Invert := port("data");
                port("copy") := port("data")
            }
        } else {
            port("data").via(Invert).via(mask()).to(port("result"));
            port("data").to(port("copy"));
        }
        assert_eq!(*events.borrow(), ["data", "mask", "result", "data", "copy"]);
        assert!(c.verify());
        c
    };
    let c = build(true);
    assert_eq!(c.mlir(), build(false).mlir());
    nzea_test::simulate(
        &c,
        "Pipeline",
        r#"
module tb;
  logic [7:0] data;
  wire [7:0] result, copy;
  Pipeline dut(.*);
  initial begin
    for (int i = 0; i < 256; i++) begin
      data = i;
      #1;
      if (result !== (~data & 8'h0f) || copy !== data) $fatal(1, "link order %d", i);
    end
    $display("BEHAVIOR_PASS link");
    $finish;
  end
endmodule
"#,
    );
}
