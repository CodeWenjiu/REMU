use std::fmt::Write;

use nzea::Generator;
use rtl_core::{
    Xlen,
    back::int::{Div, DivStyle, Mul, MulStyle},
};

fn mask(width: u32) -> u64 {
    u64::MAX >> (64 - width)
}

fn signed(value: u64, width: u32) -> i128 {
    let shift = 64 - width;
    i128::from(((value << shift) as i64) >> shift)
}

fn mul_result(width: u32, op: u32, a: u64, b: u64) -> u64 {
    let product = match op {
        0 | 4 => a.wrapping_mul(b),
        1 => ((signed(a, width) * signed(b, width)) >> width) as u64,
        2 => ((signed(a, width) * i128::from(b)) >> width) as u64,
        3 => ((u128::from(a) * u128::from(b)) >> width) as u64,
        _ => unreachable!(),
    };
    if op == 4 {
        signed(product, 32) as u64
    } else {
        product & mask(width)
    }
}

fn div_result(style: DivStyle, width: u32, op: u32, a: u64, b: u64) -> (u64, u32) {
    let bits = if op >= 4 { 32 } else { width };
    let [a, b] = [a, b].map(|x| {
        if op & 1 == 0 {
            signed(x, bits)
        } else {
            i128::from(x & mask(bits))
        }
    });
    let value = match (op & 2 != 0, b == 0) {
        (false, true) => -1,
        (true, true) => a,
        (false, false) => a / b,
        (true, false) => a % b,
    };
    let result = if op >= 4 {
        signed(value as u64, 32) as u64
    } else {
        value as u64 & mask(width)
    };
    let latency = if b == 0 || (a == -(1_i128 << (width - 1)) && b == -1) {
        1
    } else {
        let significant = 128 - a.unsigned_abs().leading_zeros();
        match style {
            DivStyle::Restoring1b => 1 + width,
            _ if a.abs() < b.abs() => 2,
            DivStyle::EarlyOut => 2 + significant,
            DivStyle::Radix4 => 2 + significant.div_ceil(2),
        }
    };
    (result, latency)
}

#[test]
fn mul_arithmetic_and_timing() {
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        let width = xlen.width();
        for style in [
            MulStyle::Balanced,
            MulStyle::DeepPipe,
            MulStyle::Dsp,
            MulStyle::Iterative,
        ] {
            let pipelined = style != MulStyle::Iterative;
            let latency = if pipelined { 3 } else { width / 2 + 2 };
            let ops = if width == 64 { 5 } else { 4 };
            let tb = testbench(width, ops, pipelined, |op, a, b| {
                (mul_result(width, op, a, b), latency)
            })
            .replace("DUT_NAME", Mul::NAME)
            .replace("STYLE_NAME", &format!("{style:?}"));
            nzea_test::simulate(&Mul(xlen, style).elaborate(), Mul::NAME, &tb);
        }
    }
}

#[test]
fn div_arithmetic_and_timing() {
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        let width = xlen.width();
        for style in [DivStyle::Restoring1b, DivStyle::EarlyOut, DivStyle::Radix4] {
            let ops = if width == 64 { 8 } else { 4 };
            let tb = testbench(width, ops, false, |op, a, b| {
                div_result(style, width, op, a, b)
            })
            .replace("DUT_NAME", Div::NAME)
            .replace("STYLE_NAME", &format!("{style:?}"));
            nzea_test::simulate(&Div(xlen, style).elaborate(), Div::NAME, &tb);
        }
    }
}

fn testbench(
    width: u32,
    ops: u32,
    pipelined: bool,
    reference: impl Fn(u32, u64, u64) -> (u64, u32),
) -> String {
    let max = mask(width);
    let min = 1 << (width - 1);
    let mut pairs = vec![
        (0, 0),
        (0, 1),
        (1, 2),
        (1, 1),
        (7, 3),
        (max - 6, 3),
        (7, max - 2),
        (max - 6, max - 2),
        (min, 0),
        (min, 1),
        (min, max),
        (min, min),
        (min - 1, min),
        (max, min),
        (max, max),
        (max, 1),
        (max, 3),
        (0xaaaa_aaaa_aaaa_aaaa, 0x5555_5555_5555_5555),
        (0x1234_5678_8000_0000, 0x4321_0000_ffff_ffff),
        (0xfedc_ba98_ffff_ffff, 0x9876_5432_0000_0001),
        (0x0000_0000_8000_0001, 0x0000_0001_0000_0000),
        (0xffff_ffff_8000_0001, 0x0000_0001_ffff_ffff),
    ];
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for i in 0..width {
        pairs.push((1 << i, 1));
        pairs.push((random(), random()));
        pairs.push((random(), random() & 0xff));
    }
    let mut cases = if pipelined {
        PIPE_TEST.to_owned()
    } else {
        let (expected, latency) = reference(0, 13, 3);
        format!(
            r#"
    drive(0, 13, 3); quiet();
    drive(0, 9, 0); repeat ({latency} - 2) quiet();
    tick();
    if (done !== 1 || data !== {expected}) $fatal(1, "STYLE_NAME busy start changed result");
    quiet(); bubble(); repeat (XLEN + 3) quiet();
"#
        )
    };
    for (a, b) in pairs {
        let (a, b) = (a & max, b & max);
        for op in 0..ops {
            let (expected, latency) = reference(op, a, b);
            writeln!(
                cases,
                "    check_op({op}, 64'h{a:x}, 64'h{b:x}, 64'h{expected:x}, {latency});"
            )
            .unwrap();
        }
    }
    TB.replace("XLEN_VALUE", &width.to_string())
        .replace("OP_WIDTH", &ops.to_string())
        .replace("ARITHMETIC_CASES", &cases)
}

const TB: &str = r#"`timescale 1ns/1ps
module tb;
  localparam integer XLEN = XLEN_VALUE;
  reg clock, reset_n, start, kill;
  reg [XLEN-1:0] input_a, input_b;
  reg [OP_WIDTH-1:0] input_op;
  wire done;
  wire [XLEN-1:0] data;
  DUT_NAME dut(.*);

  task automatic tick;
    begin #2; clock = 1; #2; clock = 0; #1; end
  endtask

  task automatic drive(input integer op, input [XLEN-1:0] a, b);
    begin
      start = 1; input_op = 1 << op; input_a = a; input_b = b;
    end
  endtask

  task automatic bubble;
    begin
      start = 0; input_op = 0; input_a = '1; input_b = 0;
    end
  endtask

  task automatic quiet;
    begin
      tick();
      if (done !== 0) $fatal(1, "STYLE_NAME RV%0d unexpected done at %0t", XLEN, $time);
    end
  endtask

  task automatic check_op(input integer op, input [XLEN-1:0] a, b, expected,
                          input integer latency);
    integer cycle;
    begin
      drive(op, a, b);
      for (cycle = 1; cycle <= latency; cycle = cycle + 1) begin
        tick();
        if (done !== (cycle == latency) || (cycle == latency && data !== expected))
          $fatal(1, "STYLE_NAME RV%0d op=%0d a=%h b=%h edge=%0d/%0d done=%b data=%h expected=%h",
                 XLEN, op, a, b, cycle, latency, done, data, expected);
        bubble();
      end
      quiet();
    end
  endtask

  initial begin
    clock = 0; kill = 0; reset_n = 0;
    bubble(); quiet(); reset_n = 1;
    drive(1, '1, 3); quiet();
    drive(0, 5, 7); quiet();
    kill = 1; drive(0, 9, 11); quiet();
    kill = 0; bubble(); repeat (XLEN + 3) quiet();

    drive(0, 13, 3); quiet();
    reset_n = 0; quiet(); reset_n = 1;
    bubble(); repeat (XLEN + 3) quiet();

    drive(0, 13, 3); tick(); bubble();
    repeat (XLEN + 2) if (done !== 1) tick();
    if (done !== 1) $fatal(1, "STYLE_NAME missing completion");
    reset_n = 0; #1;
    if (done !== 1) $fatal(1, "STYLE_NAME reset must be synchronous");
    reset_n = 1; kill = 1; #1;
    if (done !== 0) $fatal(1, "STYLE_NAME kill did not mask done");
    quiet(); kill = 0; quiet();
    ARITHMETIC_CASES
    $display("BEHAVIOR_PASS STYLE_NAME RV%0d", XLEN);
    $finish;
  end
endmodule
"#;

const PIPE_TEST: &str = r#"
    drive(0, 5, 7); quiet();
    drive(1, -1, 3); quiet();
    bubble(); tick();
    if (done !== 1 || data !== 35) $fatal(1, "first product lost across bubble");
    drive(3, '1, 2); tick();
    if (done !== 1 || data !== '1) $fatal(1, "back-to-back high product");
    bubble(); quiet(); tick();
    if (done !== 1 || data !== 1) $fatal(1, "unsigned high after bubble");
    quiet();
"#;
