use nzea::{
    Circuit, Decoupled,
    Port::{Input, Output},
    Type::{Bool, Clock, UInt},
    fifo,
};
use nzea_test::simulate;

const DEPTHS: &[u32] = &[1, 2, 3, 5, 8];

#[test]
fn fifo_exact_capacity_handshake_flush_and_reset() {
    for &depth in DEPTHS {
        let c = Circuit::with_ports(
            "Fifo",
            &[
                Input("clk", Clock),
                Input("rst", Bool),
                Input("flush", Bool),
                Input("in_valid", Bool),
                Output("in_ready", Bool),
                Input("in_bits", UInt(8)),
                Output("out_valid", Bool),
                Input("out_ready", Bool),
                Output("out_bits", UInt(8)),
            ],
        );
        let domain = c.domain(c.signal("clk"), c.signal("rst"));
        let input = Decoupled {
            valid: c.signal("in_valid"),
            ready: c.signal("in_ready"),
            bits: c.signal("in_bits"),
        };
        let output = Decoupled {
            valid: c.signal("out_valid"),
            ready: c.signal("out_ready"),
            bits: c.signal("out_bits"),
        };
        fifo(domain, "queue", depth, c.signal("flush"), input, output);
        simulate(&c, "Fifo", &FIFO_TB.replace("DEPTH", &depth.to_string()));
    }
}

const FIFO_TB: &str = r#"`timescale 1ns/1ps
module tb;
  reg clk, rst, flush, in_valid, out_ready;
  reg [7:0] in_bits;
  wire in_ready, out_valid;
  wire [7:0] out_bits;
  reg [7:0] q [0:DEPTH-1];
  integer count, pop, push, idx, n, k;
  reg [31:0] lfsr;
  Fifo dut(.*);
  always #5 clk = ~clk;
  task check(input [31:0] got, input [31:0] expected, input [8*32-1:0] label);
    if (got !== expected) begin
      $display("FAIL %0s: got %0d expected %0d", label, got, expected);
      $fatal(1);
    end
  endtask
  task cycle(input rst_i, input flush_i, input in_valid_i, input [7:0] in_bits_i, input out_ready_i);
    begin
      @(negedge clk);
      rst = rst_i; flush = flush_i; in_valid = in_valid_i;
      in_bits = in_bits_i; out_ready = out_ready_i;
      #1;
      check(out_valid, count > 0, "pre out_valid");
      if (count > 0) check(out_bits, q[0], "pre out_bits");
      check(in_ready, (count < DEPTH) || out_ready, "pre in_ready");
      pop = (count > 0) && out_ready;
      push = in_valid && ((count < DEPTH) || out_ready);
      @(posedge clk); #1;
      if (rst) count = 0;
      else if (flush) count = 0;
      else begin
        if (pop) begin
          for (idx = 1; idx < DEPTH; idx = idx + 1) q[idx - 1] = q[idx];
          count = count - 1;
        end
        if (push) begin
          q[count] = in_bits;
          count = count + 1;
        end
      end
      check(out_valid, count > 0, "out_valid");
      if (count > 0) check(out_bits, q[0], "out_bits");
      check(in_ready, (count < DEPTH) || out_ready, "in_ready");
    end
  endtask
  initial begin
    clk = 0; rst = 1; flush = 0; in_valid = 0; in_bits = 0; out_ready = 0;
    count = 0; lfsr = 32'hc001d00d;
    @(posedge clk); #1;
    check(out_valid, 0, "init out_valid"); check(in_ready, 1, "init in_ready");
    cycle(0, 0, 1, 8'ha1, 0);
    cycle(0, 0, 1, 8'ha2, 1);
    for (k = 1; k < DEPTH; k = k + 1)
      cycle(0, 0, 1, 8'ha2 + k, 0);
    cycle(0, 0, 1, 8'hee, 0);
    for (k = 0; k < 2 * DEPTH + 2; k = k + 1)
      cycle(0, 0, 1, 8'h40 + k, 1);
    cycle(0, 1, 1, 8'hf0, 1);
    cycle(0, 0, 1, 8'hb1, 0);
    for (k = 1; k < DEPTH; k = k + 1)
      cycle(0, 0, 1, 8'hb1 + k, 0);
    cycle(1, 1, 1, 8'hd0, 1);
    for (n = 0; n < 400; n = n + 1) begin
      lfsr = {lfsr[30:0], lfsr[31] ^ lfsr[21] ^ lfsr[1] ^ lfsr[0]};
      cycle(lfsr[5:0] == 6'h00, lfsr[11:6] == 6'h00,
            lfsr[12] | lfsr[13], lfsr[23:16], lfsr[14] & lfsr[15]);
    end
    for (n = 0; n < DEPTH + 2; n = n + 1)
      cycle(0, 0, 0, 8'h00, 1);
    cycle(0, 0, 0, 8'h00, 0);
    $display("BEHAVIOR_PASS fifo DEPTH");
    $finish;
  end
endmodule
"#;
