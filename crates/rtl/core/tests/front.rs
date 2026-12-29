use nzea::Generator;
use rtl_core::{BpuConfig, CoreConfig, CorePolicy, Predecode, Xlen, front::Front};

fn simulate_front(policy: CorePolicy, steps: &str) {
    let front = Front(CoreConfig {
        xlen: Xlen::Rv32,
        policy,
        reset_pc: 0x8000_0000,
        has_m: false,
        has_c: false,
        has_f: false,
    });
    let tb = r#"
module tb;
  reg clock = 0, reset_n = 0, flush = 0, valid = 0, ready = 0;
  reg req_ready = 1;
  reg [31:0] inst;
  reg [3:0] epoch = 0;
  wire req_valid, accept, decoded;
  wire [31:0] req_addr;
  wire [3:0] req_epoch;
  wire [31:0] pc, next_pc, imm;
  wire [4:0] rd;
  Front dut(
    .clock(clock), .reset_n(reset_n), .flush_valid(flush), .flush_next_pc(32'h80000100),
    .ibus_req_valid(req_valid), .ibus_req_ready(req_ready),
    .ibus_req_bits_addr(req_addr), .ibus_req_bits_user(req_epoch),
    .ibus_resp_valid(valid), .ibus_resp_ready(accept),
    .ibus_resp_bits_data(inst), .ibus_resp_bits_user(epoch), .ibus_resp_bits_id(1'b0),
    .bp_update_valid(1'b0), .resolution_valid(1'b0), .issued(1'b0), .ras_clear(1'b0),
    .out_ready(ready), .out_valid(decoded), .out_bits_pc(pc), .out_bits_next_pc(next_pc),
    .out_bits_rd_index(rd), .out_bits_imm(imm)
  );
  task tick;
    #1; clock = 1; #1; clock = 0;
  endtask
  task check_head(input [31:0] addr, input [4:0] index);
    if (decoded !== 1 || pc !== addr || next_pc !== addr + 4 || rd !== index || imm !== index)
      $fatal(1, "expected ADDI x%0d at %h, got %b %h %h x%0d %h", index, addr, decoded, pc, next_pc, rd, imm);
  endtask
  initial begin
    TEST_STEPS
    $display("BEHAVIOR_PASS front");
    $finish;
  end
endmodule
"#
    .replace("TEST_STEPS", steps);
    nzea_test::simulate(&front.elaborate(), Front::NAME, &tb);
}

#[test]
fn full_instruction_buffer_breaks_ready_path_and_flush_discards_queued_decode() {
    simulate_front(
        CorePolicy {
            ibuf_depth: 2,
            bpu: None,
            ..CorePolicy::BASELINE
        },
        r#"
    tick(); reset_n = 1; tick();
    valid = 1; inst = 32'h00100093; tick();
    check_head(32'h80000000, 1);
    inst = 32'h00200113; tick();
    inst = 32'h00300193; ready = 1; #1;
    if (accept !== 0) $fatal(1, "full buffer accepted a response while popping");
    check_head(32'h80000000, 1);
    tick();
    if (accept !== 1) $fatal(1, "no simultaneous push and pop");
    check_head(32'h80000004, 2);
    tick();
    check_head(32'h80000008, 3);
    ready = 0; valid = 0; flush = 1; tick();
    if (decoded !== 0) $fatal(1, "flush retained an instruction");
    flush = 0; tick();
    valid = 1; tick();
    if (decoded !== 0) $fatal(1, "accepted an old epoch");
    inst = 32'h00400213; epoch = 1; tick();
    check_head(32'h80000100, 4);
"#,
    );
}

#[test]
fn stalled_jal_restarts_fetch_only_after_decode_accepts_it() {
    for early_restart in [false, true] {
        let policy = CorePolicy {
            bpu: Some(BpuConfig {
                predecode: Predecode::Jal,
                early_restart,
                ..BpuConfig::BASELINE
            }),
            ..CorePolicy::BASELINE
        };
        let steps = r#"
    tick(); reset_n = 1;
    repeat (3) begin
      #1;
      if (req_valid !== 1 || req_epoch !== 0) $fatal(1, "missing initial request");
      tick();
    end
    req_ready = 0; valid = 1; inst = 32'h0200006f;
    repeat (2) begin
      #1;
      if (accept !== 0 || decoded !== 1 || pc !== 32'h80000000 || next_pc !== 32'h80000020)
        $fatal(1, "stalled JAL changed or disappeared");
      if (req_valid !== !EARLY) $fatal(1, "wrong request gating during stall");
      tick();
    end
    ready = 1; #1;
    if (accept !== 1 || decoded !== 1 || req_valid !== !EARLY) $fatal(1, "JAL handshake");
    tick();
    inst = 32'h00000013; #1;
    if (req_valid !== EARLY || accept !== 1 || decoded !== 0)
      $fatal(1, "wrong restart latency or leaked fall-through");
    if (EARLY && (req_addr !== 32'h80000020 || req_epoch !== 1))
      $fatal(1, "early restart issued the wrong address or epoch");
    tick();
    req_ready = 1; #1;
    if (req_valid !== 1 || req_addr !== 32'h80000020 || req_epoch !== 1)
      $fatal(1, "wrong target request");
    if (accept !== 1 || decoded !== 0) $fatal(1, "stale response reached decode");
    tick();
    epoch = 1; inst = 32'h00400213; #1;
    check_head(32'h80000020, 4);
"#
        .replace("EARLY", if early_restart { "1'b1" } else { "1'b0" });
        simulate_front(policy, &steps);
    }
}
