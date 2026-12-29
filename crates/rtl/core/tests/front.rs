use nzea::Generator;
use rtl_core::{BpuConfig, CoreConfig, CorePolicy, Predecode, TargetPolicy, Xlen, front::Front};

fn simulate_front(xlen: Xlen, has_c: bool, policy: CorePolicy, steps: &str) {
    let front = Front(CoreConfig {
        isa: rtl_core::Isa {
            has_c,
            ..rtl_core::Isa::i(xlen)
        },
        policy,
        reset_pc: 0x8000_0000,
    });
    let tb = r#"
module tb;
  localparam XLEN = XLEN_VALUE;
  reg clock = 0, reset_n = 0, flush = 0, valid = 0, ready = 0;
  reg req_ready = 1;
  reg [XLEN-1:0] inst, redirect = 32'h80000100;
  reg [3:0] epoch = 0;
  reg train = 0, push = 0, pop = 0;
  reg [XLEN-1:0] link;
  reg [XLEN-1:0] writer, target;
  reg [1:0] count;
  wire req_valid, accept, decoded;
  wire [XLEN-1:0] req_addr;
  wire [3:0] req_epoch;
  wire [XLEN-1:0] pc, next_pc, imm;
  wire [4:0] rd;
  Front dut(
    .clock(clock), .reset_n(reset_n), .flush_valid(flush), .flush_next_pc(redirect),
    .ibus_req_valid(req_valid), .ibus_req_ready(req_ready),
    .ibus_req_bits_addr(req_addr), .ibus_req_bits_user(req_epoch),
    .ibus_resp_valid(valid), .ibus_resp_ready(accept),
    .ibus_resp_bits_data(inst), .ibus_resp_bits_user(epoch), .ibus_resp_bits_id(1'b0),
    RAS_PORTS
    BRANCH_KIND
    .bp_update_valid(train), .bp_update_bits_pc(writer), .bp_update_bits_taken(1'b1),
    .bp_update_bits_target(target), .bp_update_bits_pht_count(count),
    .resolution_valid(1'b0), .issued(1'b0), .ras_clear(1'b0),
    .out_ready(ready), .out_valid(decoded), .out_bits_pc(pc), .out_bits_next_pc(next_pc),
    .out_bits_rd_index(rd), .out_bits_imm(imm)
  );
  task tick;
    #1; clock = 1; #1; clock = 0;
  endtask
  task check_head(input [XLEN-1:0] addr, input [4:0] index);
    if (decoded !== 1 || pc !== addr || next_pc !== addr + 4 || rd !== index || imm !== index)
      $fatal(1, "expected ADDI x%0d at %h, got %b %h %h x%0d %h", index, addr, decoded, pc, next_pc, rd, imm);
  endtask
  task fetch_word(input [3:0] tag, input [XLEN-1:0] addr, input [31:0] word);
    req_ready = 1; #1;
    if (req_valid !== 1 || req_epoch !== tag || req_addr !== (addr & ~(XLEN/8-1)))
      $fatal(1, "expected fetch %h epoch %h, got %b %h epoch %h", addr, tag, req_valid, req_addr, req_epoch);
    tick(); req_ready = 0;
    epoch = tag; valid = 1; inst = {2{word}}; #1;
    if (accept !== 0) $fatal(1, "response lost under backpressure at %h", addr);
    if (decoded !== 1 || pc !== addr) $fatal(1, "expected decode at %h, got %b %h", addr, decoded, pc);
  endtask
  initial begin
    TEST_STEPS
    $display("BEHAVIOR_PASS front");
    $finish;
  end
endmodule
"#
    .replace("XLEN_VALUE", &xlen.width().to_string())
    .replace(
        "RAS_PORTS",
        if policy.frontend.bpu.and_then(|b| b.ras_depth).is_some() {
            ".bp_update_bits_push(push), .bp_update_bits_pop(pop), .bp_update_bits_link(link),"
        } else {
            ""
        },
    )
    .replace(
        "BRANCH_KIND",
        if policy.frontend.bpu.is_some_and(|b| b.target_policy != TargetPolicy::Shared) {
            ".bp_update_bits_conditional(1'b1),"
        } else {
            ""
        },
    )
    .replace("TEST_STEPS", steps);
    nzea_test::simulate(&front.elaborate(), Front::NAME, &tb);
}

#[test]
fn full_instruction_buffer_breaks_ready_path_and_flush_discards_queued_decode() {
    simulate_front(
        Xlen::Rv32,
        false,
        CorePolicy {
            frontend: rtl_core::FrontendConfig {
                buffer: rtl_core::InstructionBuffer::Registered(2),
                bpu: None,
            },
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
fn compressed_fetch_flushes_a_full_ibuf_and_drops_stale_responses() {
    let policy = CorePolicy {
        frontend: rtl_core::FrontendConfig {
            buffer: rtl_core::InstructionBuffer::Registered(2),
            bpu: None,
        },
        ..CorePolicy::BASELINE
    };
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        simulate_front(
            xlen,
            true,
            policy,
            r#"
    tick(); reset_n = 1; tick();
    valid = 1; inst = {2{32'h4109_4085}};
    #1;
    if (accept !== 1 || req_valid !== 1) $fatal(1, "first halfword stalled");
    tick();
    if (accept !== 0 || dut.ifu.out_valid !== 1 || dut.ifu.out_bits_pc !== 32'h80000002)
      $fatal(1, "saved upper halfword did not stall the next response");
    tick();
    repeat (3) begin
      #1;
      if (accept !== 0 || decoded !== 1 || pc !== 32'h80000000 || next_pc !== 32'h80000002 ||
          dut.out_bits_is_rvc !== 1 || rd !== 1 || imm !== 1)
        $fatal(1, "compressed decode changed under backpressure");
      tick(); req_ready = 0;
    end
    redirect = 32'h80000106; flush = 1; #1;
    if (accept !== 1 || req_valid !== 0) $fatal(1, "redirect did not drain blocked response");
    tick();
    flush = 0; req_ready = 1; #1;
    if (decoded !== 0 || accept !== 1 || req_valid !== 1 || req_epoch !== 1 ||
        req_addr !== (XLEN == 64 ? 32'h80000100 : 32'h80000104))
      $fatal(1, "wrong restart while draining old epoch");
    tick();
    epoch = 1; inst = XLEN == 64 ? 64'h0213_0001_4109_4085 : 32'h0213_0001;
    tick(); valid = 0; tick();
    if (decoded !== 0) $fatal(1, "stale or incomplete instruction reached decode");
    valid = 1; inst = 32'h4285_0040; tick(); valid = 0; tick();
    check_head(32'h80000106, 4);
    if (dut.out_bits_is_rvc !== 0) $fatal(1, "crossing ADDI marked compressed");
    ready = 1; tick();
    if (decoded !== 1 || pc !== 32'h8000010a || next_pc !== 32'h8000010c ||
        dut.out_bits_is_rvc !== 1 || rd !== 5 || imm !== 1)
      $fatal(1, "lost compressed instruction after crossing ADDI");
    tick();
    if (decoded !== 0) $fatal(1, "unexpected trailing instruction");
"#,
        );
    }
}

#[test]
fn compressed_prediction_holds_until_accept_and_yields_to_flush() {
    let mut policy = CorePolicy::BASELINE;
    policy.frontend.bpu = Some(BpuConfig::BASELINE);
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        simulate_front(
            xlen,
            true,
            policy,
            r#"
    req_ready = 0; tick(); reset_n = 1;
    writer = 32'h80000002; target = 32'h80000022; count = 1;
    train = 1; tick(); train = 0; repeat (3) tick();
    fetch_word(0, 32'h80000000, 32'he005_e005);
    if (next_pc !== writer || dut.out_bits_pht_count !== 0)
      $fatal(1, "upper branch prediction leaked into lower halfword");
    ready = 1; #1;
    if (accept !== 1) $fatal(1, "first instruction did not consume the word");
    tick(); ready = 0; valid = 0;
    target = 32'h80000042; count = 2; train = 1;
    repeat (5) begin
      #1;
      if (decoded !== 1 || pc !== writer || next_pc !== 32'h80000022 ||
          dut.out_bits_pht_count !== 2 || req_epoch !== 0)
        $fatal(1, "stalled prediction changed or restarted early");
      tick(); train = 0;
    end
    ready = 1; tick(); ready = 0;
    fetch_word(1, 32'h80000022, 32'h4085_0001);
    if (rd !== 1 || imm !== 1) $fatal(1, "wrong target halfword");
    redirect = writer; flush = 1; tick(); flush = 0; valid = 0;
    fetch_word(2, writer, 32'he025_0001);
    if (next_pc !== target || dut.out_bits_pht_count !== 3)
      $fatal(1, "retrained prediction missing on refetch");
    flush = 1; ready = 1; #1;
    if (decoded !== 0) $fatal(1, "prediction accepted during flush");
    tick(); flush = 0; ready = 0; valid = 0;
    fetch_word(3, writer, 32'h4109_0001);
    if (next_pc !== 32'h80000004 || rd !== 2 || imm !== 2)
      $fatal(1, "stale taken prediction redirected a non-branch");
    ready = 1; tick();
    if (req_epoch !== 3) $fatal(1, "non-branch restarted fetch");
"#,
        );
    }
}

#[test]
fn compressed_compact_target_reconstructs_the_previous_page_and_hashed_set() {
    let mut policy = CorePolicy::BASELINE;
    policy.frontend.bpu = Some(BpuConfig {
        targets: 64,
        protection: 0,
        target_policy: TargetPolicy::Conditional,
        compact_target: true,
        hash: true,
        ahead: true,
        ..BpuConfig::BASELINE
    });
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        simulate_front(
            xlen,
            true,
            policy,
            r#"
    req_ready = 0; tick(); reset_n = 1;
    writer = 32'h80000002; target = 32'h7ffffff6; count = 1;
    train = 1; tick(); train = 0; repeat (3) tick();
    fetch_word(0, 32'h80000000, 32'hf875_0001);
    ready = 1; tick(); valid = 0; #1;
    if (decoded !== 1 || pc !== writer || next_pc !== target)
      $fatal(1, "lost page crossing or offset in compact target %h", next_pc);
    tick(); ready = 0;
    fetch_word(1, target, 32'h4085_0001);
    if (rd !== 1 || imm !== 1) $fatal(1, "wrong halfword after backward page crossing");
"#,
        );
    }
}

#[test]
fn compressed_return_tags_and_links_preserve_halfword_addresses() {
    let mut policy = CorePolicy::BASELINE;
    policy.frontend.bpu = Some(BpuConfig {
        ras_depth: Some(2),
        return_entries: 4,
        ..BpuConfig::BASELINE
    });
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        simulate_front(
            xlen,
            true,
            policy,
            r#"
    req_ready = 0; tick(); reset_n = 1;
    train = 1; writer = 32'h80000002; target = 32'h80000030; count = 0;
    pop = 1; tick(); pop = 0;
    writer = 32'h80000020; link = 64'h80000000_80000016;
    push = 1; tick(); push = 0; train = 0;
    fetch_word(0, 32'h80000000, 32'h8082_8082);
    if (next_pc !== 32'h80000002) $fatal(1, "return tag aliased across halfwords");
    ready = 1; tick(); valid = 0; #1;
    if (decoded !== 1 || pc !== 32'h80000002 || next_pc !== link)
      $fatal(1, "return target lost address bits");
    tick();
    if (req_epoch !== 1 || req_addr !== (link & ~(XLEN/8-1)))
      $fatal(1, "incorrect return request");
"#,
        );
    }
}

#[test]
fn compressed_jump_uses_its_own_length_for_both_restart_timings() {
    for early_restart in [false, true] {
        let mut policy = CorePolicy::BASELINE;
        policy.frontend.bpu = Some(BpuConfig {
            predecode: Predecode::Jal,
            early_restart,
            ..BpuConfig::BASELINE
        });
        let steps = r#"
    req_ready = 0; tick(); reset_n = 1;
    fetch_word(0, 32'h80000000, 32'ha011_a009);
    if (next_pc !== 32'h80000002) $fatal(1, "C.J +2 must fall through");
    ready = 1; tick(); valid = 0; ready = 0; #1;
    repeat (3) begin
      if (req_epoch !== 0 || decoded !== 1 || pc !== 32'h80000002 || next_pc !== 32'h80000006)
        $fatal(1, "C.J +4 lost its target while stalled");
      tick();
    end
    ready = 1; tick(); ready = 0; #1;
    if (req_epoch !== EARLY || decoded !== 0) $fatal(1, "wrong redirect latency");
    if (!EARLY) tick();
    fetch_word(1, 32'h80000006, 32'h4085_0001);
    if (rd !== 1 || imm !== 1) $fatal(1, "wrong instruction after C.J");
"#
        .replace("EARLY", if early_restart { "1'b1" } else { "1'b0" });
        for xlen in [Xlen::Rv32, Xlen::Rv64] {
            simulate_front(xlen, true, policy, &steps);
        }
    }
}

#[test]
fn stalled_jal_restarts_fetch_only_after_decode_accepts_it() {
    for early_restart in [false, true] {
        let policy = CorePolicy {
            frontend: rtl_core::FrontendConfig {
                bpu: Some(BpuConfig {
                    predecode: Predecode::Jal,
                    early_restart,
                    ..BpuConfig::BASELINE
                }),
                ..CorePolicy::BASELINE.frontend
            },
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
        simulate_front(Xlen::Rv32, false, policy, &steps);
    }
}

#[test]
fn empty_buffer_bypasses_once_then_holds_the_stalled_head() {
    let mut policy = CorePolicy::BASELINE;
    policy.frontend.buffer = rtl_core::InstructionBuffer::FallThrough(2);
    policy.frontend.bpu = None;
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        simulate_front(
            xlen,
            false,
            policy,
            r#"
    tick(); reset_n = 1; tick();
    valid = 1; ready = 1; inst = {2{32'h00100093}}; #1;
    check_head(32'h80000000, 1);
    tick(); valid = 0; #1;
    if (decoded !== 0) $fatal(1, "replayed bypassed word");
    valid = 1; ready = 0; inst = {2{32'h00200113}}; tick();
    inst = {2{32'h00300193}}; #1;
    check_head(32'h80000004, 2);
    tick(); ready = 1; inst = {2{32'h00400213}}; #1;
    if (accept !== 0) $fatal(1, "full buffer propagated ready");
    check_head(32'h80000004, 2);
    tick();
    if (accept !== 1) $fatal(1, "missed simultaneous push and pop");
    check_head(32'h80000008, 3);
    tick(); valid = 0; #1;
    check_head(32'h8000000c, 4);
    tick();
    if (decoded !== 0) $fatal(1, "unexpected buffered instruction");
"#,
        );
    }
}
