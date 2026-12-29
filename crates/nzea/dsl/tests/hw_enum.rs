use std::panic::{AssertUnwindSafe, catch_unwind};

use nzea::{
    Circuit,
    Port::{Input, Output},
    Type::{SInt, UInt},
    hw_enum,
};

hw_enum! { enum Dense { A, B, C } }
hw_enum! { enum Sparse { A = 1, B = 3, C = 7 } }
hw_enum! { #[one_hot] enum Hot { A, B, C } }
hw_enum! { #[width(3)] enum Phase { Idle, Run, Finish, Settle } }

#[test]
fn match_covers_dense_sparse_and_one_hot_encodings() {
    assert_eq!(Dense::WIDTH, 2);
    assert_eq!(Sparse::WIDTH, 3);
    assert_eq!(Hot::WIDTH, 3);
    assert_eq!(Hot::C.lit(), 4);
    let c = Circuit::with_ports(
        "EnumSelect",
        &[
            Input("key", UInt(3)),
            Output("dense", UInt(4)),
            Output("sparse", UInt(4)),
            Output("hot", UInt(4)),
        ],
    );
    let key = c.signal("key");
    let default = c.uint(15, 4);
    let mut visited = Vec::new();
    let dense = Dense::bind(key.bits(1, 0)).select_or(default, |v| {
        visited.push(v);
        match v {
            Dense::A | Dense::C => default.uint_like(9),
            Dense::B => default.uint_like(10),
        }
    });
    assert_eq!(visited, [Dense::A, Dense::B, Dense::C]);
    c.signal("dense").connect(dense);
    c.signal("sparse")
        .connect(Sparse::bind(key).select_or(default, |v| default.uint_like(v.lit() + 1)));
    c.signal("hot")
        .connect(Hot::bind(key).select_or(default, |v| default.uint_like(v.lit() + 1)));
    let trace = c.trace();
    let enums = &trace.modules["EnumSelect"].enums;
    assert_eq!(enums["Dense"].variants["C"], 2);
    assert_eq!(enums["Sparse"].variants["C"], 7);
    assert_eq!(enums["Hot"].variants["C"], 4);
    nzea_test::simulate(
        &c,
        "EnumSelect",
        r#"
module tb;
  reg [2:0] key;
  wire [3:0] dense, sparse, hot;
  EnumSelect dut(.*);
  integer i;
  initial begin
    for (i = 0; i < 8; i = i + 1) begin
      key = i; #1;
      if (dense !== (i % 4 == 3 ? 15 : i % 4 == 1 ? 10 : 9)) $fatal(1, "dense %d", i);
      if (sparse !== (i == 1 || i == 3 || i == 7 ? i + 1 : 15)) $fatal(1, "sparse %d", i);
      if (hot !== (i == 1 || i == 2 || i == 4 ? i + 1 : 15)) $fatal(1, "one-hot %d", i);
    end
    $display("BEHAVIOR_PASS enum select");
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn next_state_holds_unused_codes_and_honors_hardware_enables() {
    use Phase::*;

    let c = Circuit::with_ports(
        "NextState",
        &[
            Input("key", UInt(3)),
            Input("enable", UInt(1)),
            Output("next", UInt(3)),
        ],
    );
    let state = Phase::bind(c.signal("key"));
    let next = state.select(|s| match s {
        Idle => state.next_if(c.signal("enable"), Run),
        Run => state.variant(Finish),
        Finish => state.variant(Settle),
        Settle => state.variant(Idle),
    });
    c.signal("next").connect(next.value());
    nzea_test::simulate(
        &c,
        "NextState",
        r#"
module tb;
  reg [2:0] key;
  reg enable;
  wire [2:0] next;
  NextState dut(.*);
  integer i;
  initial begin
    for (i = 0; i < 16; i = i + 1) begin
      {enable, key} = i; #1;
      if (next !== (key >= 4 ? key : key == 0 ? enable : (key + 1) % 4))
        $fatal(1, "state %d enable %b next %d", key, enable, next);
    end
    $display("BEHAVIOR_PASS next state");
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn enum_binding_and_branches_check_type_and_circuit() {
    let c = Circuit::with_ports("Check", &[Input("key", UInt(2)), Input("signed", SInt(2))]);
    let other = Circuit::new("Other", &[]);
    let key = c.signal("key");
    let signed = c.signal("signed");
    let foreign = other.uint(0, 2);
    let state = Dense::bind(key);
    let invalid: &[&dyn Fn()] = &[
        &|| {
            Phase::bind(key);
        },
        &|| {
            Dense::bind(signed);
        },
        &|| {
            state.select_or(key, |_| signed);
        },
        &|| {
            state.select_or(key, |_| foreign);
        },
        &|| {
            state.select_or(foreign, |_| key);
        },
    ];
    for &case in invalid {
        assert!(catch_unwind(AssertUnwindSafe(case)).is_err());
    }
    assert!(c.verify());
}
