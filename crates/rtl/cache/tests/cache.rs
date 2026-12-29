use nzea::Generator;
use rtl_cache::{
    AddrRange,
    CacheAccess::{self, ReadOnly, ReadWrite},
    CacheConfig, CacheParameter, DCache, ICache, Replacement,
    WritePolicy::{WriteBack, WriteThrough},
};

fn parameter(access: CacheAccess) -> CacheParameter {
    parameter_with(access, 2, 2)
}

fn parameter_with(access: CacheAccess, sets: u32, ways: u32) -> CacheParameter {
    CacheParameter {
        addr_width: 32,
        data_width: 32,
        user_width: 4,
        id_width: 2,
        config: CacheConfig {
            sets,
            ways,
            line_bytes: 8,
            replacement: Replacement::Plru,
            access,
        },
        cacheable: vec![AddrRange::new(0x8000_0000, 0x1000)],
        outstanding: 2,
    }
}

#[test]
fn geometry_is_checked_before_computing_bit_widths() {
    let mut cfg = parameter(ReadOnly).config;
    for (sets, ways, line_bytes, field) in [
        (0, 2, 4, "sets"),
        (1, 2, 4, "sets"),
        (3, 2, 4, "sets"),
        (2, 0, 4, "ways"),
        (2, 1, 4, "ways"),
        (2, 3, 4, "ways"),
        (2, 2, 0, "lineBytes"),
        (2, 2, 2, "lineBytes"),
        (2, 2, 6, "lineBytes"),
        (2, 2, 1 << 29, "lineBytes"),
    ] {
        cfg.sets = sets;
        cfg.ways = ways;
        cfg.line_bytes = line_bytes;
        let error = cfg.validate(32).unwrap_err();
        assert!(error.contains(field), "{error}");
    }
}

#[test]
fn replacement_width_is_independent_of_cli_size_limits() {
    let mut cfg = parameter_with(ReadOnly, 2048, 65536).config;
    for replacement in [Replacement::Random, Replacement::Nmru] {
        cfg.replacement = replacement;
        cfg.ways = 65536;
        cfg.validate(32).unwrap();
        cfg.ways = 131072;
        assert!(cfg.validate(32).unwrap_err().contains("ways <= 65536"));
    }
    cfg.replacement = Replacement::Plru;
    cfg.validate(32).unwrap();
}

#[test]
fn bus_width_constrains_valid_geometry() {
    let mut cfg = parameter(ReadWrite(WriteBack)).config;
    cfg.validate(64).unwrap();
    for width in [0, 4, 12, 24] {
        assert!(cfg.validate(width).is_err());
    }
    cfg.line_bytes = 4;
    cfg.validate(32).unwrap();
    assert!(cfg.validate(64).unwrap_err().contains("bus word"));
    cfg.sets = 32;
    cfg.validate(8).unwrap();
    cfg.sets = 64;
    assert!(cfg.validate(8).unwrap_err().contains("tag"));
}

#[test]
fn cache_ports_keep_wide_data_and_optional_write_fields() {
    let mut params = parameter(ReadOnly);
    params.addr_width = 128;
    params.data_width = 128;
    params.config.line_bytes = 32;
    let ports = ICache(params).ports();
    let c = nzea::Circuit::with_ports("WideCache", &ports);
    let io = rtl_cache::CacheIo::bind(&c);
    assert_eq!(io.top.req.bits.addr.width(), 128);
    assert!(io.top.req.bits.wdata.is_none());
    assert_eq!(io.top.resp.bits.data.width(), 128);
    assert_eq!(io.bottom.req.bits.wdata().width(), 128);
    assert_eq!(io.bottom.req.bits.wstrb().width(), 16);
}

#[test]
fn cache_parameter_validation_reports_invalid_connections_and_windows() {
    let mut params = parameter(ReadOnly);
    params.validate().unwrap();
    params.data_width = 64;
    assert!(params.validate().unwrap_err().contains("lite_bus"));
    params.data_width = 32;
    params.cacheable[0] = AddrRange {
        base: u64::MAX,
        size: 1,
    };
    assert!(params.validate().unwrap_err().contains("overflows"));
    params.cacheable.clear();
    assert!(params.validate().unwrap_err().contains("cacheable window"));
}

#[test]
fn cache_generators_check_upstream_access() {
    ICache(parameter(ReadOnly)).validate().unwrap();
    assert!(
        DCache(parameter(ReadOnly))
            .validate()
            .unwrap_err()
            .contains("read-write")
    );
    for policy in [WriteThrough, WriteBack] {
        DCache(parameter(ReadWrite(policy))).validate().unwrap();
        assert!(
            ICache(parameter(ReadWrite(policy)))
                .validate()
                .unwrap_err()
                .contains("read-only")
        );
    }
}

#[test]
#[should_panic(expected = "DCache requires read-write access")]
fn data_cache_rejects_read_only_before_elaboration() {
    DCache(parameter(ReadOnly)).ports();
}

#[test]
#[should_panic(expected = "ICache requires read-only access")]
fn instruction_cache_rejects_write_back_before_elaboration() {
    ICache(parameter(ReadWrite(WriteBack))).ports();
}

#[test]
#[should_panic(expected = "ways must be a power of two >= 2, got 0")]
fn data_cache_checks_geometry_before_elaboration() {
    DCache(parameter_with(ReadWrite(WriteThrough), 2, 0)).ports();
}

fn testbench(dut: &str, pass: &str, body: &str) -> String {
    HARNESS
        .replace("__DUT__", dut)
        .replace("__PASS__", pass)
        .replace("__BODY__", body)
}

const HARNESS: &str = r#"`timescale 1ns/1ps
module tb;
  reg clock;
  reg reset_n;
  reg top_req_valid;
  wire top_req_ready;
  reg [31:0] top_req_bits_addr;
  reg [31:0] top_req_bits_wdata;
  reg top_req_bits_wen;
  reg [3:0] top_req_bits_wstrb;
  reg [3:0] top_req_bits_user;
  reg [1:0] top_req_bits_id;
  wire top_resp_valid;
  reg top_resp_ready;
  wire [31:0] top_resp_bits_data;
  wire [3:0] top_resp_bits_user;
  wire [1:0] top_resp_bits_id;
  wire bottom_req_valid;
  reg bottom_req_ready;
  wire [31:0] bottom_req_bits_addr;
  wire [31:0] bottom_req_bits_wdata;
  wire bottom_req_bits_wen;
  wire [3:0] bottom_req_bits_wstrb;
  wire [3:0] bottom_req_bits_user;
  wire [1:0] bottom_req_bits_id;
  wire bottom_resp_valid;
  wire bottom_resp_ready;
  wire [31:0] bottom_resp_bits_data;
  wire [3:0] bottom_resp_bits_user;
  wire [1:0] bottom_resp_bits_id;

  __DUT__ dut(.*);

  reg [31:0] mem [0:1023];
  reg [31:0] q_data [0:15];
  reg [3:0] q_user [0:15];
  reg [1:0] q_id [0:15];
  integer q_head, q_tail, q_count;
  assign bottom_resp_valid = (q_count != 0);
  assign bottom_resp_bits_data = q_data[q_head];
  assign bottom_resp_bits_user = q_user[q_head];
  assign bottom_resp_bits_id = q_id[q_head];

  reg [31:0] log_addr [0:63];
  reg [31:0] log_wdata [0:63];
  reg [3:0] log_wstrb [0:63];
  reg log_wen [0:63];
  integer log_n, read_n, write_n;
  integer mi, mj, midx;

  always #5 clock = ~clock;

`ifdef NZEA_TRACE
  // Sample the handshake before the rising edge replaces the current response.
  reg sample_clock = 0;
  always begin
    #4 sample_clock = 1;
    #1 sample_clock = 0;
    #5;
  end
`endif

  always @(posedge clock) begin
    if (!reset_n) begin
      q_head <= 0;
      q_tail <= 0;
      q_count <= 0;
      log_n <= 0;
      read_n <= 0;
      write_n <= 0;
    end else begin
      if (bottom_req_valid && bottom_req_ready) begin
        midx = bottom_req_bits_addr[11:2];
        if (bottom_req_bits_wen) begin
          for (mj = 0; mj < 4; mj = mj + 1)
            if (bottom_req_bits_wstrb[mj])
              mem[midx][8*mj +: 8] <= bottom_req_bits_wdata[8*mj +: 8];
          q_data[q_tail] <= 32'h0;
          write_n <= write_n + 1;
        end else begin
          q_data[q_tail] <= mem[midx];
          read_n <= read_n + 1;
        end
        q_user[q_tail] <= bottom_req_bits_user;
        q_id[q_tail] <= bottom_req_bits_id;
        q_tail <= (q_tail + 1) & 15;
        log_addr[log_n] <= bottom_req_bits_addr;
        log_wdata[log_n] <= bottom_req_bits_wdata;
        log_wstrb[log_n] <= bottom_req_bits_wstrb;
        log_wen[log_n] <= bottom_req_bits_wen;
        log_n <= log_n + 1;
      end
      if (bottom_resp_valid && bottom_resp_ready)
        q_head <= (q_head + 1) & 15;
      if ((bottom_req_valid && bottom_req_ready) &&
          !(bottom_resp_valid && bottom_resp_ready))
        q_count <= q_count + 1;
      else if (!(bottom_req_valid && bottom_req_ready) &&
               (bottom_resp_valid && bottom_resp_ready))
        q_count <= q_count - 1;
    end
  end

  task automatic issue_top(
    input [31:0] addr,
    input [31:0] wdata,
    input wen,
    input [3:0] wstrb,
    input [3:0] user,
    input [1:0] id
  );
  begin
    top_req_valid = 1'b1;
    top_req_bits_addr = addr;
    top_req_bits_wdata = wdata;
    top_req_bits_wen = wen;
    top_req_bits_wstrb = wstrb;
    top_req_bits_user = user;
    top_req_bits_id = id;
    while (!top_req_ready) @(negedge clock);
    @(posedge clock);
    @(negedge clock);
    top_req_valid = 1'b0;
  end
  endtask

  task automatic await_resp(
    input [31:0] exp_data,
    input [3:0] exp_user,
    input [1:0] exp_id,
    input [8*40-1:0] label
  );
  begin
    while (!top_resp_valid) @(negedge clock);
    if (top_resp_bits_data !== exp_data ||
        top_resp_bits_user !== exp_user ||
        top_resp_bits_id !== exp_id)
      $fatal(1, "FAIL %0s data=%h exp=%h user=%h/%h id=%h/%h",
             label, top_resp_bits_data, exp_data,
             top_resp_bits_user, exp_user, top_resp_bits_id, exp_id);
    top_resp_ready = 1'b1;
    @(posedge clock);
    @(negedge clock);
    top_resp_ready = 1'b0;
  end
  endtask

  task automatic read_word(
    input [31:0] addr,
    input [3:0] user,
    input [1:0] id,
    input [31:0] exp_data,
    input [8*40-1:0] label
  );
  begin
    issue_top(addr, 32'h0, 1'b0, 4'h0, user, id);
    await_resp(exp_data, user, id, label);
  end
  endtask

  task automatic store_word(
    input [31:0] addr,
    input [31:0] wdata,
    input [3:0] wstrb,
    input [3:0] user,
    input [1:0] id,
    input [8*40-1:0] label
  );
  begin
    issue_top(addr, wdata, 1'b1, wstrb, user, id);
    await_resp(32'h0, user, id, label);
  end
  endtask

  initial begin
    clock = 1'b0;
    reset_n = 1'b0;
    top_req_valid = 1'b0;
    top_req_bits_addr = 32'h0;
    top_req_bits_wdata = 32'h0;
    top_req_bits_wen = 1'b0;
    top_req_bits_wstrb = 4'h0;
    top_req_bits_user = 4'h0;
    top_req_bits_id = 2'h0;
    top_resp_ready = 1'b0;
    bottom_req_ready = 1'b1;
    q_head = 0;
    q_tail = 0;
    q_count = 0;
    for (mi = 0; mi < 1024; mi = mi + 1)
      mem[mi] = 32'h5a00_0000 | (mi << 2);
    for (mi = 0; mi < 16; mi = mi + 1) begin
      q_data[mi] = 32'h0;
      q_user[mi] = 4'h0;
      q_id[mi] = 2'h0;
    end
    log_n = 0;
    read_n = 0;
    write_n = 0;
    repeat (3) @(posedge clock);
    @(negedge clock);
    reset_n = 1'b1;
    @(posedge clock);
    @(negedge clock);
    __BODY__
    $display("BEHAVIOR_PASS __PASS__");
    $finish;
  end
endmodule
"#;

#[test]
fn pulse_observes_refills_hits_and_write_through_on_the_cache_ports()
-> Result<(), nzea_test::WaveError> {
    let reads = r#"
    read_word(32'h8000_0004, 4'h5, 2'h2, 32'h5a00_0004, "miss");
    read_word(32'h8000_0000, 4'h3, 2'h1, 32'h5a00_0000, "hit");
"#;
    let writes = r#"
    store_word(32'h8000_0004, 32'hdead_beef, 4'hf, 4'h6, 2'h1, "store hit");
    read_word(32'h8000_0004, 4'h1, 2'h0, 32'hdead_beef, "store hit cached");
"#;
    let icache = ICache(parameter(ReadOnly)).elaborate();
    let (dcache, _) =
        rtl_common::stat::with_stats(|| DCache(parameter(ReadWrite(WriteThrough))).elaborate());
    for (name, design, body, requests) in [
        (ICache::NAME, icache, reads.to_owned(), 2),
        (DCache::NAME, dcache, format!("{reads}{writes}"), 4),
    ] {
        let tb = testbench(name, "pulse", &body);
        let mut sim = nzea_test::simulate_with_trace(&design, name, &tb)?;
        let mut cache = sim
            .dut("tb.dut")?
            .clocked_by("tb", "sample_clock")?
            .events(include_str!("../src/cache.pulse"))?;
        assert_eq!(cache.count("accept")?, requests);
        assert_eq!(cache.count("resp")?, requests);
        assert_eq!(cache.count("top.req.fire && top.req.blocked")?, 0);
        assert_eq!(cache.count("refillState == RefillState.Finish")?, 1);
        assert!(cache.count("refilling")? > 0);
        let beats = cache.rows("sample(beat && !bottom.req.bits.wen, bottom.req.bits.addr)")?;
        let addresses: Vec<_> = beats.iter().map(|beat| beat.values[0]).collect();
        assert_eq!(addresses, [Some(0x8000_0000), Some(0x8000_0004)]);
        if name == DCache::NAME {
            assert_eq!(cache.count("beat && bottom.req.bits.wen")?, 1);
            assert!(cache.count("store_held")? > 0);
            assert!(cache.count("load_wait")? > 0);
        } else {
            assert!(cache.count("refill_wait")? > 0);
            assert!(cache.count("top.req.bits.wen").is_err());
        }
    }
    Ok(())
}

#[test]
fn icache_read_miss_hit_uncached_and_backpressure() {
    let body = r#"
    read_word(32'h8000_0004, 4'h5, 2'h2, 32'h5a00_0004, "icache miss");
    if (read_n !== 2 || log_n !== 2)
      $fatal(1, "expected two line reads after miss, read_n=%0d log_n=%0d", read_n, log_n);
    if (log_wen[0] !== 1'b0 || log_wen[1] !== 1'b0)
      $fatal(1, "icache refill issued a write");
    if (log_addr[0] !== 32'h8000_0000 || log_addr[1] !== 32'h8000_0004)
      $fatal(1, "refill addresses %h %h", log_addr[0], log_addr[1]);

    issue_top(32'h8000_0000, 32'h0, 1'b0, 4'h0, 4'h3, 2'h1);
    while (!top_resp_valid) @(negedge clock);
    repeat (3) begin
      if (!top_resp_valid || top_resp_bits_data !== 32'h5a00_0000 ||
          top_resp_bits_user !== 4'h3 || top_resp_bits_id !== 2'h1)
        $fatal(1, "hit response unstable under backpressure");
      @(negedge clock);
    end
    top_resp_ready = 1'b1;
    @(posedge clock);
    @(negedge clock);
    top_resp_ready = 1'b0;
    if (read_n !== 2 || log_n !== 2)
      $fatal(1, "hit refetched: read_n=%0d log_n=%0d", read_n, log_n);

    read_word(32'h8000_0010, 4'h7, 2'h2, 32'h5a00_0010, "second line miss");
    if (read_n !== 4)
      $fatal(1, "second line fill read count %0d", read_n);
    read_word(32'h8000_0000, 4'h2, 2'h0, 32'h5a00_0000, "first line still valid");
    if (read_n !== 4)
      $fatal(1, "first line evicted while second way free: %0d", read_n);

    read_word(32'h4000_0104, 4'h9, 2'h3, 32'h5a00_0104, "uncached read");
    if (read_n !== 5 || log_addr[4] !== 32'h4000_0104 || log_wen[4] !== 1'b0)
      $fatal(1, "uncached read request mismatch n=%0d addr=%h", read_n, log_addr[4]);
    read_word(32'h4000_0104, 4'h9, 2'h3, 32'h5a00_0104, "uncached repeat");
    if (read_n !== 6 || log_addr[5] !== 32'h4000_0104)
      $fatal(1, "uncached repeat reused stale response n=%0d", read_n);

    bottom_req_ready = 1'b0;
    issue_top(32'h8000_0020, 32'h0, 1'b0, 4'h0, 4'ha, 2'h1);
    while (!bottom_req_valid) @(negedge clock);
    repeat (4) begin
      if (!bottom_req_valid || bottom_req_bits_addr !== 32'h8000_0020)
        $fatal(1, "bottom request unstable under backpressure addr=%h",
               bottom_req_bits_addr);
      if (top_resp_valid)
        $fatal(1, "response appeared before refill request accepted");
      @(negedge clock);
    end
    bottom_req_ready = 1'b1;
    await_resp(32'h5a00_0020, 4'ha, 2'h1, "backpressured refill");
    if (read_n !== 8)
      $fatal(1, "backpressured refill read count %0d", read_n);
"#;
    nzea_test::simulate(
        &ICache(parameter(ReadOnly)).elaborate(),
        "ICache",
        &testbench("ICache", "icache", body),
    );
}

#[test]
fn icache_refills_single_beat_and_pipelined_lines_in_word_order() {
    for beats in [1, 8] {
        let mut params = parameter(ReadOnly);
        params.config.line_bytes = beats * 4;
        params.outstanding = 4;
        let body = format!(
            r#"
    begin : check_refill
      integer i, overlap;
      overlap = 0;
      issue_top(32'h8000_0100 + 4 * ({beats} - 1), 0, 0, 0, 4'h5, 2'h1);
      while (!top_resp_valid) begin
        if (bottom_req_valid && bottom_req_ready && bottom_resp_valid && bottom_resp_ready)
          overlap = overlap + 1;
        @(negedge clock);
      end
      await_resp(32'h5a00_0100 + 4 * ({beats} - 1), 4'h5, 2'h1, "last word");
      if ({beats} > 1 && overlap == 0) $fatal(1, "no overlapping request and response");
      for (i = 0; i < {beats}; i = i + 1) begin
        if (log_addr[i] !== 32'h8000_0100 + 4 * i) $fatal(1, "address at beat %d", i);
        read_word(32'h8000_0100 + 4 * i, 4'h6, 2'h2, 32'h5a00_0100 + 4 * i, "installed word");
      end
      if (read_n !== {beats}) $fatal(1, "unexpected refill count %d", read_n);
    end
"#
        );
        nzea_test::simulate(
            &ICache(params).elaborate(),
            "ICache",
            &testbench("ICache", "refill-order", &body),
        );
    }
}

#[test]
fn icache_holds_a_completed_refill_until_acknowledged() {
    let mut params = parameter(ReadOnly);
    params.config.line_bytes = 16;
    params.outstanding = 1;
    let body = r#"
    issue_top(32'h8000_000c, 0, 0, 0, 4'h5, 2'h1);
    issue_top(32'h8000_0000, 0, 0, 0, 4'h6, 2'h2);
    while (!top_resp_valid) @(negedge clock);
    repeat (4) begin
      if (!top_resp_valid || top_resp_bits_data !== 32'h5a00_000c ||
          top_resp_bits_user !== 4'h5 || top_resp_bits_id !== 2'h1)
        $fatal(1, "refill response changed before acknowledgement");
      @(negedge clock);
    end
    await_resp(32'h5a00_000c, 4'h5, 2'h1, "held refill");
    await_resp(32'h5a00_0000, 4'h6, 2'h2, "queued read of installed line");
    if (read_n !== 4)
      $fatal(1, "expected one four-beat refill, got %0d reads", read_n);
"#;
    nzea_test::simulate(
        &ICache(params).elaborate(),
        "ICache",
        &testbench("ICache", "held-refill", body),
    );
}

#[test]
fn icache_four_way_valid_bits_and_reset() {
    let body = r#"
    read_word(32'h8000_0008, 4'h1, 2'h0, 32'h5a00_0008, "set1 miss");
    read_word(32'h8000_0000, 4'h2, 2'h1, 32'h5a00_0000, "fill way0");
    read_word(32'h8000_0010, 4'h3, 2'h2, 32'h5a00_0010, "fill way1");
    read_word(32'h8000_0020, 4'h4, 2'h3, 32'h5a00_0020, "fill way2");
    read_word(32'h8000_0030, 4'h5, 2'h0, 32'h5a00_0030, "fill way3");
    if (read_n !== 10 || log_n !== 10)
      $fatal(1, "four-way fill accounting read_n=%0d log_n=%0d", read_n, log_n);
    read_word(32'h8000_0000, 4'h6, 2'h1, 32'h5a00_0000, "hit way0");
    read_word(32'h8000_0010, 4'h6, 2'h2, 32'h5a00_0010, "hit way1");
    read_word(32'h8000_0020, 4'h6, 2'h3, 32'h5a00_0020, "hit way2");
    read_word(32'h8000_0030, 4'h6, 2'h0, 32'h5a00_0030, "hit way3");
    read_word(32'h8000_0008, 4'h6, 2'h1, 32'h5a00_0008, "hit set1");
    if (read_n !== 10 || log_n !== 10)
      $fatal(1, "four-way hit refetched read_n=%0d log_n=%0d", read_n, log_n);
    read_word(32'h8000_0040, 4'h7, 2'h2, 32'h5a00_0040, "evict one way");
    if (read_n !== 12 || log_n !== 12)
      $fatal(1, "five tags overfilled set read_n=%0d log_n=%0d", read_n, log_n);

    @(negedge clock);
    reset_n = 1'b0;
    @(posedge clock);
    @(negedge clock);
    reset_n = 1'b1;
    repeat (2) @(posedge clock);
    @(negedge clock);
    read_word(32'h8000_0000, 4'h8, 2'h0, 32'h5a00_0000, "post-reset miss");
    if (read_n !== 2 || log_n !== 2)
      $fatal(1, "reset did not clear valid bits read_n=%0d log_n=%0d", read_n, log_n);
"#;
    nzea_test::simulate(
        &ICache(parameter_with(ReadOnly, 2, 4)).elaborate(),
        "ICache",
        &testbench("ICache", "icache4", body),
    );
}

#[test]
fn dcache_write_through_store_and_backpressure() {
    let body = r#"
    read_word(32'h8000_0004, 4'h5, 2'h2, 32'h5a00_0004, "dcache miss");
    if (read_n !== 2 || log_n !== 2)
      $fatal(1, "dcache line fill read_n=%0d log_n=%0d", read_n, log_n);
    read_word(32'h8000_0000, 4'h3, 2'h1, 32'h5a00_0000, "dcache hit");
    if (read_n !== 2 || log_n !== 2)
      $fatal(1, "dcache hit refetched read_n=%0d log_n=%0d", read_n, log_n);

    store_word(32'h8000_0004, 32'hdead_beef, 4'hf, 4'h6, 2'h1, "store hit");
    if (write_n !== 1 || log_n !== 3 || log_wen[2] !== 1'b1)
      $fatal(1, "store hit write accounting write_n=%0d log_n=%0d wen=%b",
             write_n, log_n, log_wen[2]);
    if (log_addr[2] !== 32'h8000_0004 || log_wdata[2] !== 32'hdead_beef ||
        log_wstrb[2] !== 4'hf)
      $fatal(1, "store hit write request addr=%h wdata=%h strb=%h",
             log_addr[2], log_wdata[2], log_wstrb[2]);
    read_word(32'h8000_0004, 4'h1, 2'h0, 32'hdead_beef, "store hit cached");
    if (read_n !== 2 || log_n !== 3)
      $fatal(1, "store hit corrupted cache read_n=%0d log_n=%0d", read_n, log_n);

    store_word(32'h8000_0004, 32'h1122_3344, 4'b0101, 4'h6, 2'h2, "partial hit");
    if (write_n !== 2 || log_n !== 4 || log_wstrb[3] !== 4'b0101 ||
        log_wdata[3] !== 32'h1122_3344)
      $fatal(1, "partial store write request mismatch");
    read_word(32'h8000_0004, 4'h1, 2'h0, 32'hde22_be44, "partial merge");
    if (read_n !== 2 || log_n !== 4)
      $fatal(1, "partial store refetched read_n=%0d log_n=%0d", read_n, log_n);

    store_word(32'h8000_0010, 32'hcafe_f00d, 4'b1100, 4'h4, 2'h3, "store miss");
    if (write_n !== 3 || log_n !== 5 || read_n !== 2)
      $fatal(1, "store miss should write without allocate write_n=%0d read_n=%0d",
             write_n, read_n);
    if (log_addr[4] !== 32'h8000_0010 || log_wdata[4] !== 32'hcafe_f00d ||
        log_wstrb[4] !== 4'b1100 || log_wen[4] !== 1'b1)
      $fatal(1, "store miss write request mismatch addr=%h wdata=%h strb=%h",
             log_addr[4], log_wdata[4], log_wstrb[4]);
    read_word(32'h8000_0010, 4'h4, 2'h3, 32'hcafe_0010, "store miss refill");
    if (read_n !== 4 || log_n !== 7)
      $fatal(1, "store miss readback read_n=%0d log_n=%0d", read_n, log_n);

    issue_top(32'h8000_0000, 32'h0, 1'b0, 4'h0, 4'hb, 2'h2);
    while (!top_resp_valid) @(negedge clock);
    repeat (3) begin
      if (!top_resp_valid || top_resp_bits_data !== 32'h5a00_0000 ||
          top_resp_bits_user !== 4'hb || top_resp_bits_id !== 2'h2)
        $fatal(1, "load response unstable under backpressure");
      @(negedge clock);
    end
    top_resp_ready = 1'b1;
    @(posedge clock);
    @(negedge clock);
    top_resp_ready = 1'b0;
    if (log_n !== 7)
      $fatal(1, "backpressured hit issued bottom request log_n=%0d", log_n);

    bottom_req_ready = 1'b0;
    issue_top(32'h4000_0200, 32'h1357_9bdf, 1'b1, 4'hf, 4'h8, 2'h2);
    while (!bottom_req_valid) @(negedge clock);
    repeat (4) begin
      if (!bottom_req_valid || bottom_req_bits_addr !== 32'h4000_0200 ||
          !bottom_req_bits_wen || bottom_req_bits_wdata !== 32'h1357_9bdf ||
          bottom_req_bits_wstrb !== 4'hf)
        $fatal(1, "store request unstable under backpressure addr=%h wen=%b",
               bottom_req_bits_addr, bottom_req_bits_wen);
      @(negedge clock);
    end
    bottom_req_ready = 1'b1;
    await_resp(32'h0, 4'h8, 2'h2, "backpressured store");
    if (write_n !== 4 || log_n !== 8 || log_addr[7] !== 32'h4000_0200 ||
        log_wdata[7] !== 32'h1357_9bdf)
      $fatal(1, "backpressured store write mismatch write_n=%0d log_n=%0d addr=%h",
             write_n, log_n, log_addr[7]);
"#;
    nzea_test::simulate(
        &DCache(parameter(ReadWrite(WriteThrough))).elaborate(),
        "DCache",
        &testbench("DCache", "dcache-wt", body),
    );
}

#[test]
fn dcache_write_back_dirty_eviction_and_clean_replacement() {
    let body = r#"
    read_word(32'h8000_0000, 4'h1, 2'h0, 32'h5a00_0000, "fill A");
    read_word(32'h8000_0010, 4'h2, 2'h1, 32'h5a00_0010, "fill B");
    if (read_n !== 4 || log_n !== 4)
      $fatal(1, "fill lines read_n=%0d log_n=%0d", read_n, log_n);

    issue_top(32'h8000_0014, 32'h1122_3344, 1'b1, 4'hf, 4'h5, 2'h2);
    while (!top_resp_valid) @(negedge clock);
    repeat (3) begin
      if (!top_resp_valid || top_resp_bits_data !== 32'h0 ||
          top_resp_bits_user !== 4'h5 || top_resp_bits_id !== 2'h2)
        $fatal(1, "write-back store response unstable under backpressure");
      @(negedge clock);
    end
    top_resp_ready = 1'b1;
    @(posedge clock);
    @(negedge clock);
    top_resp_ready = 1'b0;
    if (write_n !== 0 || log_n !== 4)
      $fatal(1, "write-back store hit wrote through write_n=%0d log_n=%0d",
             write_n, log_n);

    read_word(32'h8000_0014, 4'h3, 2'h1, 32'h1122_3344, "dirty read hit");
    if (read_n !== 4 || log_n !== 4)
      $fatal(1, "dirty read hit refetched read_n=%0d log_n=%0d", read_n, log_n);
    read_word(32'h8000_0000, 4'h1, 2'h0, 32'h5a00_0000, "touch A");
    if (read_n !== 4 || log_n !== 4)
      $fatal(1, "touch A hit refetched");

    read_word(32'h8000_0024, 4'h7, 2'h3, 32'h5a00_0024, "fill C evicts dirty B");
    if (write_n !== 2 || read_n !== 6 || log_n !== 8)
      $fatal(1, "dirty eviction accounting write_n=%0d read_n=%0d log_n=%0d",
             write_n, read_n, log_n);
    if (log_wen[4] !== 1'b1 || log_wen[5] !== 1'b1 ||
        log_wen[6] !== 1'b0 || log_wen[7] !== 1'b0)
      $fatal(1, "eviction log order wrong wen=%b%b%b%b",
             log_wen[4], log_wen[5], log_wen[6], log_wen[7]);
    if (log_addr[4] !== 32'h8000_0010 || log_addr[5] !== 32'h8000_0014 ||
        log_addr[6] !== 32'h8000_0020 || log_addr[7] !== 32'h8000_0024)
      $fatal(1, "eviction/refill addresses %h %h %h %h",
             log_addr[4], log_addr[5], log_addr[6], log_addr[7]);
    if (log_wdata[4] !== 32'h5a00_0010 || log_wdata[5] !== 32'h1122_3344 ||
        log_wstrb[4] !== 4'hf || log_wstrb[5] !== 4'hf)
      $fatal(1, "write-back data/strb %h %h %h %h",
             log_wdata[4], log_wdata[5], log_wstrb[4], log_wstrb[5]);

    read_word(32'h8000_0014, 4'h9, 2'h0, 32'h1122_3344, "read back evicted B");
    if (read_n !== 8 || write_n !== 2 || log_n !== 10)
      $fatal(1, "read back accounting write_n=%0d read_n=%0d log_n=%0d",
             write_n, read_n, log_n);
    if (log_wen[8] !== 1'b0 || log_wen[9] !== 1'b0 ||
        log_addr[8] !== 32'h8000_0010 || log_addr[9] !== 32'h8000_0014)
      $fatal(1, "clean eviction wrote back or refill wrong addr %h %h",
             log_addr[8], log_addr[9]);
"#;
    nzea_test::simulate(
        &DCache(parameter(ReadWrite(WriteBack))).elaborate(),
        "DCache",
        &testbench("DCache", "dcache-wb", body),
    );
}

#[test]
fn elaborate_cache() {
    nzea_test::lower(&ICache(parameter(ReadOnly)).elaborate(), "ICache");
    nzea_test::lower(
        &DCache(parameter(ReadWrite(WriteThrough))).elaborate(),
        "DCache",
    );
    nzea_test::lower(
        &DCache(parameter(ReadWrite(WriteBack))).elaborate(),
        "DCache",
    );
}
