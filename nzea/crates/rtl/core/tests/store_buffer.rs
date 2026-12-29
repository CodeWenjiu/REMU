use nzea::Generator;
use rtl_common::fabric::AddrRange;
use rtl_core::{
    CoreConfig, CorePolicy, Isa, MemoryConfig, Xlen,
    back::{int::AluStyle, mem::MemPath},
};

fn memory_config(xlen: Xlen, alu: AluStyle, cq_depth: u32, memory: MemoryConfig) -> CoreConfig {
    let mut policy = CorePolicy::BASELINE;
    policy.backend.cq_depth = cq_depth;
    policy.memory = memory;
    policy.implementation.alu = alu;
    CoreConfig {
        isa: Isa::i(xlen),
        policy,
        reset_pc: 0x8000_0000,
    }
}

fn store_buffer_config() -> CoreConfig {
    memory_config(
        Xlen::Rv32,
        AluStyle::Compact,
        4,
        MemoryConfig {
            store_buffer_depth: 4,
            format_in_lsu: true,
        },
    )
}

fn simulate_directed(body: &str) {
    let ranges = [AddrRange::new(0x1000_0000, 0x1000)];
    let design = MemPath(store_buffer_config(), &ranges).elaborate();
    let tb = HARNESS.replace("@BODY@", body);
    nzea_test::simulate(&design, MemPath::NAME, &tb);
}

#[test]
fn memory_path_configurations_lower() {
    let ranges = [AddrRange::new(0x1000_0000, 8)];
    let cases = [
        (AluStyle::Compact, 0, true, 4),
        (AluStyle::Compact, 0, false, 4),
        (AluStyle::Compact, 0, false, 0),
        (AluStyle::Compact, 2, true, 4),
        (AluStyle::Compact, 2, false, 4),
        (AluStyle::Compact, 4, true, 4),
        (AluStyle::Compact, 4, false, 4),
        (AluStyle::Carry, 4, false, 4),
    ];
    for xlen in [Xlen::Rv32, Xlen::Rv64] {
        for (alu, store_buffer_depth, format_in_lsu, cq_depth) in cases {
            let cfg = memory_config(
                xlen,
                alu,
                cq_depth,
                MemoryConfig {
                    store_buffer_depth,
                    format_in_lsu,
                },
            );
            let design = MemPath(cfg, &ranges).elaborate();
            assert!(design.verify());
            let _ = nzea_test::lower(&design, MemPath::NAME);
        }
    }
}

#[test]
fn carry_mmio_matches_wrapping_sum_at_window_edges() {
    use std::fmt::Write;
    let ranges = [
        AddrRange::new(0, 0x1000),
        AddrRange::new(0x20_0000, 32),
        AddrRange::new(0x200_0000, 0xc000),
        AddrRange::new(0x1000_0040, 0xc0),
    ];
    let mut cfg = store_buffer_config();
    cfg.policy.implementation.alu = AluStyle::Carry;
    let mut body = String::from("    queue_can_accept = 0;\n");
    for range in ranges {
        for edge in [range.base() as u32, range.end_exclusive() as u32] {
            for addr in [edge.wrapping_sub(1), edge, edge.wrapping_add(1)] {
                let expected = u8::from(ranges.iter().any(|r| r.contains(u64::from(addr))));
                for disp in [0u32, 1, 0x7ff, 0xffff_f800, u32::MAX, 0x3456_7890] {
                    let base = addr.wrapping_sub(disp);
                    writeln!(
                        body,
                        "    issue(OP_LW, 32'h{base:x}, 32'h{disp:x}, 0, 1); #1;"
                    )
                    .unwrap();
                    writeln!(body, "    check(path_result_is_mmio === 1'b{expected}, \"MMIO {base:x}+{disp:x}\");").unwrap();
                }
            }
        }
    }
    nzea_test::simulate(
        &MemPath(cfg, &ranges).elaborate(),
        MemPath::NAME,
        &HARNESS.replace("@BODY@", &body),
    );
}

#[test]
fn commit_then_drain_and_ack() {
    simulate_directed(COMMIT_DRAIN_BODY);
}

#[test]
fn flush_preserves_committed_drops_uncommitted() {
    simulate_directed(FLUSH_BODY);
}

#[test]
fn forwards_youngest_store_on_complete_overlap() {
    simulate_directed(FORWARD_YOUNGEST_BODY);
}

#[test]
fn partial_overlap_blocks_load_until_flush() {
    simulate_directed(PARTIAL_OVERLAP_BODY);
}

#[test]
fn mmio_store_and_load_with_backpressure() {
    simulate_directed(MMIO_BODY);
}

#[test]
fn forward_response_stalls_returning_bus_data() {
    simulate_directed(FORWARD_BUS_INTERACTION_BODY);
}

const COMMIT_DRAIN_BODY: &str = r#"
    dbus_req_ready = 1;
    issue(OP_SW, 32'h8000_0000, 32'd0, 32'h1122_3344, 1'b1);
    #1;
    check(queue_store_push === 1'b1, "push store_push");
    check(path_done === 1'b1, "push done");
    check(path_slot_release === 1'b1, "push slot_release");
    check(dbus_req_valid === 1'b0, "push no bus request");
    check(path_result_is_mmio === 1'b0, "push not mmio");
    check6(queue_req_tag, 6'h20, "push req_tag store tag");
    tick();

    idle_issue();
    queue_commit_store = 1'b1;
    dbus_req_ready = 1;
    #1;
    check(dbus_req_valid === 1'b0, "uncommitted store holds bus");
    check(queue_store_push === 1'b0, "no push on commit");
    tick();

    idle_issue();
    queue_commit_store = 1'b0;
    dbus_req_ready = 1'b1;
    #1;
    check(dbus_req_valid === 1'b1, "committed store requests drain");
    check(dbus_req_bits_wen === 1'b1, "drain is write");
    check32(dbus_req_bits_addr, 32'h8000_0000, "drain addr");
    check32(dbus_req_bits_wdata, 32'h1122_3344, "drain wdata");
    check4(dbus_req_bits_wstrb, 4'hf, "drain wstrb");
    check6(dbus_req_bits_user, 6'h20, "drain user store tag");
    check(path_done === 1'b0, "drain no path done");
    check(path_slot_release === 1'b0, "drain no slot_release");
    check(drained === 1'b0, "drain not drained before");
    tick();

    idle_issue();
    dbus_req_ready = 1'b0;
    #1;
    check(bus_req_count == 1, "drain counts one bus request");
    check32(cap_addr, 32'h8000_0000, "captured drain addr");
    check32(cap_wdata, 32'h1122_3344, "captured drain data");
    check(cap_wen === 1'b1, "captured drain wen");
    check4(cap_wstrb, 4'hf, "captured drain strb");
    check6(cap_user, 6'h20, "captured drain user");
    check(dbus_req_valid === 1'b0, "no repeat drain");
    check(drained === 1'b0, "pending store ack blocks drained");

    dbus_resp_valid = 1'b1;
    dbus_resp_bits_user = 6'h20;
    dbus_resp_bits_data = 32'h0;
    idle_issue();
    #1;
    check(dbus_resp_ready === 1'b1, "store ack ready");
    check(queue_resp_valid === 1'b0, "store ack not load response");
    check(drained === 1'b0, "ack pending");
    tick();

    dbus_resp_valid = 1'b0;
    idle_issue();
    #1;
    check(queue_resp_valid === 1'b0, "ack no queue response");
    check(drained === 1'b1, "drained after store ack");
    check(bus_req_count == 1, "only one store bus request");
"#;

const FLUSH_BODY: &str = r#"
    dbus_req_ready = 0;
    issue(OP_SW, 32'h8000_0010, 32'd0, 32'hAAAA_0001, 1'b1);
    #1;
    check(queue_store_push === 1'b1, "push A");
    check(path_done === 1'b1, "done A");
    tick();

    idle_issue();
    queue_commit_store = 1'b1;
    #1;
    check(dbus_req_valid === 1'b0, "commit not visible before edge");
    tick();

    queue_commit_store = 1'b0;
    issue(OP_SW, 32'h8000_0014, 32'd0, 32'hBBBB_0002, 1'b1);
    #1;
    check(queue_store_push === 1'b1, "push B");
    check(path_done === 1'b1, "done B");
    check(dbus_req_valid === 1'b1, "A drain backpressured valid");
    check(dbus_req_bits_wen === 1'b1, "A drain write");
    check32(dbus_req_bits_addr, 32'h8000_0010, "A drain addr held");
    check6(dbus_req_bits_user, 6'h20, "A drain user held");
    check(path_slot_release === 1'b1, "B push slot_release");
    tick();

    idle_issue();
    queue_flush = 1'b1;
    dbus_req_ready = 0;
    #1;
    check(queue_store_push === 1'b0, "flush no push");
    check(dbus_req_valid === 1'b1, "committed A still requests during flush");
    check32(dbus_req_bits_addr, 32'h8000_0010, "A addr during flush");
    check(drained === 1'b0, "not drained during flush");
    tick();

    idle_issue();
    queue_flush = 1'b0;
    dbus_req_ready = 1'b1;
    #1;
    check(dbus_req_valid === 1'b1, "A drains after flush");
    check32(dbus_req_bits_addr, 32'h8000_0010, "A drain addr after flush");
    check32(dbus_req_bits_wdata, 32'hAAAA_0001, "A drain data after flush");
    check(dbus_req_bits_wen === 1'b1, "A drain write");
    check4(dbus_req_bits_wstrb, 4'hf, "A drain strb");
    check6(dbus_req_bits_user, 6'h20, "A drain user");
    check(path_done === 1'b0, "drain no done");
    check(path_slot_release === 1'b0, "drain no release");
    tick();

    idle_issue();
    dbus_req_ready = 1'b0;
    #1;
    check(bus_req_count == 1, "only committed A drained");
    check32(cap_addr, 32'h8000_0010, "captured preserved A addr");
    check32(cap_wdata, 32'hAAAA_0001, "captured preserved A data");
    check6(cap_user, 6'h20, "captured preserved A user");
    check(dbus_req_valid === 1'b0, "uncommitted B is gone");
    check(drained === 1'b0, "pending store ack");
    dbus_resp_valid = 1'b1;
    dbus_resp_bits_user = 6'h20;
    dbus_resp_bits_data = 32'h0;
    #1;
    check(dbus_resp_ready === 1'b1, "ack ready");
    check(queue_resp_valid === 1'b0, "ack no queue response");
    tick();
    dbus_resp_valid = 1'b0;
    idle_issue();
    #1;
    check(drained === 1'b1, "drained after A ack");
    check(bus_req_count == 1, "B never drained");
    check(dbus_req_valid === 1'b0, "no extra bus request");
"#;

const FORWARD_YOUNGEST_BODY: &str = r#"
    dbus_req_ready = 0;
    issue(OP_SW, 32'h8000_0020, 32'd0, 32'h1111_1111, 1'b1);
    #1;
    check(queue_store_push === 1'b1, "push older");
    tick();

    idle_issue();
    issue(OP_SW, 32'h8000_0020, 32'd0, 32'h2222_2222, 1'b1);
    #1;
    check(queue_store_push === 1'b1, "push younger");
    check(path_done === 1'b1, "younger done");
    tick();

    idle_issue();
    issue(OP_LW, 32'h8000_0020, 32'd0, 32'd0, 1'b1);
    #1;
    check(path_result_is_mmio === 1'b0, "load not mmio");
    check(dbus_req_valid === 1'b0, "forward avoids bus");
    check(queue_store_push === 1'b0, "load no store push");
    check(path_done === 1'b0, "forwarded load no done");
    check(path_slot_release === 1'b1, "forward slot_release");
    check(queue_resp_valid === 1'b0, "no response yet before reg");
    check6(queue_req_tag, 6'h00, "forward req_tag load tag 0");
    tick();

    idle_issue();
    dbus_req_ready = 1'b1;
    dbus_resp_valid = 1'b0;
    #1;
    check(queue_resp_valid === 1'b1, "forward resp valid");
    check6(queue_resp_bits_tag, 6'h00, "forward resp tag");
    check32(queue_resp_bits_data, 32'h2222_2222, "forward picks youngest data");
    check(dbus_resp_ready === 1'b0, "forward stalls bus response");
    check(dbus_req_valid === 1'b0, "forward response no bus req");
    check(path_done === 1'b0, "forward response no done");
    tick();

    idle_issue();
    #1;
    check(queue_resp_valid === 1'b0, "forward response ends");
    check(dbus_resp_ready === 1'b1, "bus ready restored");
"#;

const PARTIAL_OVERLAP_BODY: &str = r#"
    dbus_req_ready = 0;
    issue(OP_SW, 32'h8000_0030, 32'd0, 32'hAAAA_5555, 1'b1);
    #1;
    check(queue_store_push === 1'b1, "push full store");
    tick();

    idle_issue();
    issue(OP_SH, 32'h8000_0030, 32'd0, 32'h0000_1234, 1'b1);
    #1;
    check(queue_store_push === 1'b1, "push partial store");
    check(path_done === 1'b1, "partial done");
    tick();

    idle_issue();
    issue(OP_LW, 32'h8000_0030, 32'd0, 32'd0, 1'b1);
    dbus_req_ready = 1;
    #1;
    check(dbus_req_valid === 1'b0, "partial overlap blocks bus load");
    check(queue_store_push === 1'b0, "partial overlap no push");
    check(path_done === 1'b0, "partial overlap no done");
    check(path_slot_release === 1'b0, "partial overlap holds slot");
    check(queue_resp_valid === 1'b0, "partial overlap no response");
    check(drained === 1'b0, "sb holds entries");
    tick();

    path_issue_valid = 1;
    path_issue_first = 0;
    queue_flush = 1;
    dbus_req_ready = 1;
    #1;
    check(dbus_req_valid === 1'b0, "flush still blocks before edge");
    check(path_slot_release === 1'b0, "flush holds slot before edge");
    check(drained === 1'b0, "flush not yet applied");
    tick();

    queue_flush = 0;
    dbus_req_ready = 1;
    #1;
    check(dbus_req_valid === 1'b1, "load issues after flush cleared overlap");
    check(dbus_req_bits_wen === 1'b0, "load is read");
    check32(dbus_req_bits_addr, 32'h8000_0030, "load word addr");
    check6(dbus_req_bits_user, 6'h00, "load tag 0");
    check(path_slot_release === 1'b1, "load slot_release");
    check(path_done === 1'b0, "load no done");
    check(drained === 1'b1, "flushed stores gone before load acceptance");
    tick();
    check(drained === 1'b0, "accepted load pending");

    idle_issue();
    dbus_req_ready = 0;
    dbus_resp_valid = 1;
    dbus_resp_bits_user = 6'h00;
    dbus_resp_bits_data = 32'h1357_9BDF;
    #1;
    check(dbus_resp_ready === 1'b1, "bus response ready");
    check(queue_resp_valid === 1'b1, "bus load response valid");
    check6(queue_resp_bits_tag, 6'h00, "bus load response tag");
    check32(queue_resp_bits_data, 32'h1357_9BDF, "bus load formatted data");
    check(drained === 1'b0, "load response pending");
    check(path_done === 1'b0, "sb load no done");
    tick();

    dbus_resp_valid = 0;
    idle_issue();
    #1;
    check(bus_req_count == 1, "one load request only");
    check32(cap_addr, 32'h8000_0030, "captured load addr");
    check(cap_wen === 1'b0, "captured load read");
    check6(cap_user, 6'h00, "captured load tag");
    check(queue_resp_valid === 1'b0, "response ends");
    check(drained === 1'b1, "drained after flush and load ack");
"#;

const MMIO_BODY: &str = r#"
    queue_can_accept = 0;
    queue_irrevocable = 1;
    issue(OP_SW, 32'h1000_0000, 32'd0, 32'h55AA_1234, 1'b1);
    #1;
    check(path_result_is_mmio === 1'b1, "mmio decoded");
    check(dbus_req_valid === 1'b0, "queue can_accept blocks mmio store");
    check(path_done === 1'b0, "blocked no done");
    check(path_slot_release === 1'b0, "blocked no release");
    check(queue_store_push === 1'b0, "mmio never pushes store buffer");
    tick();

    issue(OP_SW, 32'h1000_0000, 32'd0, 32'h55AA_1234, 1'b0);
    queue_can_accept = 1;
    dbus_req_ready = 0;
    #1;
    check(path_result_is_mmio === 1'b1, "mmio still decoded");
    check(dbus_req_valid === 1'b1, "mmio store requests under backpressure");
    check(dbus_req_bits_wen === 1'b1, "mmio store write");
    check32(dbus_req_bits_addr, 32'h1000_0000, "mmio store addr");
    check32(dbus_req_bits_wdata, 32'h55AA_1234, "mmio store data");
    check4(dbus_req_bits_wstrb, 4'hf, "mmio store strb");
    check6(dbus_req_bits_user, 6'h20, "mmio store tag");
    check(path_done === 1'b0, "backpressured no done");
    check(path_slot_release === 1'b0, "backpressured no release");
    check(queue_store_push === 1'b0, "mmio store no push");
    tick();

    issue(OP_SW, 32'h1000_0000, 32'd0, 32'h55AA_1234, 1'b0);
    dbus_req_ready = 1;
    #1;
    check(dbus_req_valid === 1'b1, "mmio store fires");
    check(path_done === 1'b1, "mmio store done");
    check(path_slot_release === 1'b1, "mmio store release");
    check6(queue_req_tag, 6'h20, "mmio store req_tag");
    check(queue_store_push === 1'b0, "mmio store still no push");
    tick();

    idle_issue();
    dbus_req_ready = 0;
    #1;
    check(bus_req_count == 1, "one mmio store request");
    check32(cap_addr, 32'h1000_0000, "captured mmio addr");
    check32(cap_wdata, 32'h55AA_1234, "captured mmio data");
    check(cap_wen === 1'b1, "captured mmio wen");
    check4(cap_wstrb, 4'hf, "captured mmio strb");
    check6(cap_user, 6'h20, "captured mmio user");
    check(drained === 1'b0, "mmio store ack pending");
    check(dbus_req_valid === 1'b0, "no repeated mmio request");
    dbus_resp_valid = 1'b1;
    dbus_resp_bits_user = 6'h20;
    dbus_resp_bits_data = 32'h0;
    #1;
    check(dbus_resp_ready === 1'b1, "mmio ack ready");
    check(queue_resp_valid === 1'b0, "mmio ack not queue response");
    check(drained === 1'b0, "ack pending before edge");
    tick();
    dbus_resp_valid = 1'b0;
    idle_issue();
    #1;
    check(drained === 1'b1, "drained after mmio store ack");

    queue_irrevocable = 0;
    dbus_req_ready = 1;
    issue(OP_LW, 32'h1000_0000, 32'd0, 32'd0, 1'b1);
    #1;
    check(path_result_is_mmio === 1'b1, "mmio load decoded");
    check(dbus_req_valid === 1'b0, "irrevocable gates mmio load");
    check(path_slot_release === 1'b0, "no release while gated");
    check(path_done === 1'b0, "no done while gated");
    tick();

    issue(OP_LW, 32'h1000_0000, 32'd0, 32'd0, 1'b0);
    queue_irrevocable = 1;
    dbus_req_ready = 1;
    #1;
    check(dbus_req_valid === 1'b1, "mmio load requests");
    check(dbus_req_bits_wen === 1'b0, "mmio load read");
    check32(dbus_req_bits_addr, 32'h1000_0000, "mmio load addr");
    check6(dbus_req_bits_user, 6'h00, "mmio load tag");
    check(path_slot_release === 1'b1, "mmio load release");
    check(path_done === 1'b0, "mmio load no done");
    tick();

    idle_issue();
    dbus_req_ready = 0;
    dbus_resp_valid = 1;
    dbus_resp_bits_user = 6'h00;
    dbus_resp_bits_data = 32'hCAFE_BABE;
    #1;
    check(bus_req_count == 2, "two mmio requests");
    check32(cap_addr, 32'h1000_0000, "captured mmio load addr");
    check(cap_wen === 1'b0, "captured mmio load read");
    check6(cap_user, 6'h00, "captured mmio load tag");
    check(dbus_resp_ready === 1'b1, "mmio load resp ready");
    check(queue_resp_valid === 1'b1, "mmio load resp valid");
    check6(queue_resp_bits_tag, 6'h00, "mmio load resp tag");
    check32(queue_resp_bits_data, 32'hCAFE_BABE, "mmio load resp data");
    check(drained === 1'b0, "load pending before edge");
    check(path_done === 1'b0, "mmio load no done");
    tick();
    dbus_resp_valid = 1'b0;
    idle_issue();
    #1;
    check(queue_resp_valid === 1'b0, "mmio load resp ends");
    check(drained === 1'b1, "drained after mmio load");
"#;

const FORWARD_BUS_INTERACTION_BODY: &str = r#"
    dbus_req_ready = 1;
    issue(OP_LW, 32'h8000_0040, 32'd0, 32'd0, 1'b1);
    #1;
    check(dbus_req_valid === 1'b1, "direct load requests");
    check(dbus_req_bits_wen === 1'b0, "direct load read");
    check32(dbus_req_bits_addr, 32'h8000_0040, "direct load addr");
    check6(dbus_req_bits_user, 6'h00, "direct load tag 0");
    check(path_slot_release === 1'b1, "direct load release");
    check(path_done === 1'b0, "direct load no done");
    tick();

    issue(OP_SW, 32'h8000_0044, 32'd0, 32'h5566_7788, 1'b1);
    dbus_req_ready = 0;
    #1;
    check(queue_store_push === 1'b1, "store push during pending load");
    check(path_done === 1'b1, "store push done");
    check(path_slot_release === 1'b1, "store push release");
    check(dbus_req_valid === 1'b0, "store push no bus");
    check(drained === 1'b0, "pending load or sb blocks drained");
    tick();

    issue(OP_LW, 32'h8000_0044, 32'd0, 32'd0, 1'b1);
    dbus_req_ready = 1;
    #1;
    check(dbus_req_valid === 1'b0, "forward avoids bus");
    check(queue_store_push === 1'b0, "forward no push");
    check(path_done === 1'b0, "forward no done");
    check(path_slot_release === 1'b1, "forward release");
    check6(queue_req_tag, 6'h01, "forward req_tag tag 1");
    check(queue_resp_valid === 1'b0, "forward response not yet");
    tick();

    idle_issue();
    dbus_req_ready = 0;
    dbus_resp_valid = 1;
    dbus_resp_bits_user = 6'h00;
    dbus_resp_bits_data = 32'hB0B0_B0B0;
    #1;
    check(queue_resp_valid === 1'b1, "forward response valid");
    check6(queue_resp_bits_tag, 6'h01, "forward response tag");
    check32(queue_resp_bits_data, 32'h5566_7788, "forward response data");
    check(dbus_resp_ready === 1'b0, "forward stalls bus response");
    check(drained === 1'b0, "still pending");
    check(path_done === 1'b0, "no done");
    tick();

    idle_issue();
    dbus_req_ready = 1;
    dbus_resp_valid = 1;
    dbus_resp_bits_user = 6'h00;
    dbus_resp_bits_data = 32'hB0B0_B0B0;
    #1;
    check(dbus_resp_ready === 1'b1, "stalled bus response now ready");
    check(queue_resp_valid === 1'b1, "bus load response valid");
    check6(queue_resp_bits_tag, 6'h00, "bus load response tag");
    check32(queue_resp_bits_data, 32'hB0B0_B0B0, "bus load response data");
    check(drained === 1'b0, "store buffer still holds store");
    check(path_done === 1'b0, "bus load no done");
    tick();

    dbus_resp_valid = 1'b0;
    idle_issue();
    #1;
    check(queue_resp_valid === 1'b0, "bus response ends");
    check(dbus_resp_ready === 1'b1, "resp ready idle");
    check(bus_req_count == 1, "only the first load used the bus");
    check32(cap_addr, 32'h8000_0040, "captured first load addr");
    check6(cap_user, 6'h00, "captured first load tag");
    check(drained === 1'b0, "store still buffered");
"#;

const HARNESS: &str = r#"`timescale 1ns/1ps
module tb;
  localparam [11:0] OP_LB = 12'h001;
  localparam [11:0] OP_LH = 12'h002;
  localparam [11:0] OP_LW = 12'h004;
  localparam [11:0] OP_LBU = 12'h008;
  localparam [11:0] OP_LHU = 12'h010;
  localparam [11:0] OP_SB = 12'h020;
  localparam [11:0] OP_SH = 12'h040;
  localparam [11:0] OP_SW = 12'h080;

  reg clock;
  reg reset_n;
  reg path_issue_valid;
  reg path_issue_first;
  reg [31:0] path_issue_bits_pc;
  reg [31:0] path_issue_bits_next_pc;
  reg [1:0] path_issue_bits_pht_count;
  reg path_issue_bits_backend;
  reg [11:0] path_issue_bits_op;
  reg [4:0] path_issue_bits_rd_index;
  reg path_issue_bits_jalr_pop;
  reg [2:0] path_issue_bits_csr_type;
  reg [31:0] path_issue_bits_src_0;
  reg [31:0] path_issue_bits_src_1;
  reg [31:0] path_issue_bits_src_2;

  wire path_done;
  wire [31:0] path_result_data;
  wire [31:0] path_result_next_pc;
  wire [2:0] path_result_csr_type;
  wire [31:0] path_result_csr_data;
  wire path_result_is_mmio;
  wire path_result_is_mret;
  wire path_slot_release;

  wire [5:0] queue_req_tag;
  wire queue_resp_valid;
  wire [5:0] queue_resp_bits_tag;
  wire [31:0] queue_resp_bits_data;
  wire queue_store_push;
  reg queue_can_accept;
  reg queue_flush_risk;
  reg queue_irrevocable;
  reg queue_commit_store;
  reg queue_flush;

  wire dbus_req_valid;
  reg dbus_req_ready;
  wire [31:0] dbus_req_bits_addr;
  wire [31:0] dbus_req_bits_wdata;
  wire dbus_req_bits_wen;
  wire [3:0] dbus_req_bits_wstrb;
  wire [5:0] dbus_req_bits_user;
  wire dbus_req_bits_id;
  reg dbus_resp_valid;
  wire dbus_resp_ready;
  reg [31:0] dbus_resp_bits_data;
  reg [5:0] dbus_resp_bits_user;
  reg dbus_resp_bits_id;
  wire drained;

  MemPath dut(.*);

  always #5 clock = ~clock;

  integer bus_req_count;
  reg [31:0] cap_addr;
  reg [31:0] cap_wdata;
  reg cap_wen;
  reg [3:0] cap_wstrb;
  reg [5:0] cap_user;

  always @(posedge clock) begin
    if (!reset_n) begin
      bus_req_count <= 0;
      cap_addr <= 0;
      cap_wdata <= 0;
      cap_wen <= 0;
      cap_wstrb <= 0;
      cap_user <= 0;
    end else if (dbus_req_valid && dbus_req_ready) begin
      bus_req_count <= bus_req_count + 1;
      cap_addr <= dbus_req_bits_addr;
      cap_wdata <= dbus_req_bits_wdata;
      cap_wen <= dbus_req_bits_wen;
      cap_wstrb <= dbus_req_bits_wstrb;
      cap_user <= dbus_req_bits_user;
    end
  end

  task tick;
  begin
    @(posedge clock);
    #1;
  end
  endtask

  task idle_issue;
  begin
    path_issue_valid = 0;
    path_issue_first = 0;
    path_issue_bits_op = 0;
    path_issue_bits_src_0 = 0;
    path_issue_bits_src_1 = 0;
    path_issue_bits_src_2 = 0;
  end
  endtask

  task issue(input [11:0] op, input [31:0] base, input [31:0] disp,
             input [31:0] data, input is_first);
  begin
    path_issue_valid = 1;
    path_issue_first = is_first;
    path_issue_bits_op = op;
    path_issue_bits_src_0 = base;
    path_issue_bits_src_1 = disp;
    path_issue_bits_src_2 = data;
  end
  endtask

  task check(input cond, input [8*64-1:0] what);
  begin
    if (cond !== 1'b1) begin
      $display("FAIL %0s at time %0t", what, $time);
      $fatal(1);
    end
  end
  endtask

  task check32(input [31:0] got, input [31:0] want, input [8*64-1:0] what);
  begin
    if (got !== want) begin
      $display("FAIL %0s got=%h want=%h at time %0t", what, got, want, $time);
      $fatal(1);
    end
  end
  endtask

  task check6(input [5:0] got, input [5:0] want, input [8*64-1:0] what);
  begin
    if (got !== want) begin
      $display("FAIL %0s got=%h want=%h at time %0t", what, got, want, $time);
      $fatal(1);
    end
  end
  endtask

  task check4(input [3:0] got, input [3:0] want, input [8*64-1:0] what);
  begin
    if (got !== want) begin
      $display("FAIL %0s got=%h want=%h at time %0t", what, got, want, $time);
      $fatal(1);
    end
  end
  endtask

  initial begin
    clock = 0;
    reset_n = 0;
    path_issue_valid = 0;
    path_issue_first = 0;
    path_issue_bits_pc = 0;
    path_issue_bits_next_pc = 0;
    path_issue_bits_pht_count = 0;
    path_issue_bits_backend = 0;
    path_issue_bits_op = 0;
    path_issue_bits_rd_index = 0;
    path_issue_bits_jalr_pop = 0;
    path_issue_bits_csr_type = 0;
    path_issue_bits_src_0 = 0;
    path_issue_bits_src_1 = 0;
    path_issue_bits_src_2 = 0;
    queue_can_accept = 1;
    queue_flush_risk = 0;
    queue_irrevocable = 1;
    queue_commit_store = 0;
    queue_flush = 0;
    dbus_req_ready = 0;
    dbus_resp_valid = 0;
    dbus_resp_bits_data = 0;
    dbus_resp_bits_user = 0;
    dbus_resp_bits_id = 0;
    bus_req_count = 0;
    cap_addr = 0;
    cap_wdata = 0;
    cap_wen = 0;
    cap_wstrb = 0;
    cap_user = 0;
    tick();
    reset_n = 1;
    idle_issue();
    #1;
@BODY@
    $display("BEHAVIOR_PASS mem_path");
    $finish;
  end
endmodule
"#;
