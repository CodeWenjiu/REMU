use nzea::Generator;
use rtl_cache::{CacheAccess, CacheConfig, Replacement, WritePolicy};
use rtl_core::{CoreConfig, Xlen};
use rtl_tile::{Memory, NzeaTile};

fn tile(memory: Memory, cached: bool) -> NzeaTile {
    let cache = |access| {
        cached.then_some(CacheConfig {
            sets: 64,
            ways: 4,
            line_bytes: 16,
            replacement: Replacement::Plru,
            access,
        })
    };
    NzeaTile {
        core: CoreConfig {
            isa: rtl_core::Isa {
                has_m: true,
                ..rtl_core::Isa::i(Xlen::Rv32)
            },
            reset_pc: 0x8000_0000,
            policy: rtl_core::CorePolicy::BASELINE,
        },
        clock_hz: 50_000_000,
        icache: cache(CacheAccess::ReadOnly),
        dcache: cache(CacheAccess::ReadWrite(WritePolicy::WriteThrough)),
        tcm: true,
        memory,
    }
}

#[test]
fn internal_ram_tile_lowers() {
    nzea_test::lower(&tile(Memory::Local, true).elaborate(), NzeaTile::NAME);
}

#[test]
fn local_ram_tile_boots_and_finishes_with_async_ram_clock() {
    for cached in [false, true] {
        nzea_test::simulate(
            &tile(Memory::Local, cached).elaborate(),
            NzeaTile::NAME,
            TB_LOCAL,
        );
    }
}

#[test]
fn tile_boots_and_finishes_with_and_without_caches() {
    for cached in [false, true] {
        let top = tile(
            Memory::External {
                bytes: 512 * 1024 * 1024,
            },
            cached,
        );
        nzea_test::simulate(&top.elaborate(), NzeaTile::NAME, TB);
    }
}

const TB_LOCAL: &str = r#"
module tb;
  reg clock=0, ram_clock=0, reset=1, time_reset=1;
  wire uart16550_txd, finisher_finished, clint_timer_interrupt;
  NzeaTile dut(.*);
  always #5 clock=!clock;
  always #7 ram_clock=!ram_clock;
  initial begin
    dut.ram.mem.mem_ext.Memory[0]=32'h00000097;
    dut.ram.mem.mem_ext.Memory[1]=32'h00600113;
    dut.ram.mem.mem_ext.Memory[2]=32'h00700193;
    dut.ram.mem.mem_ext.Memory[3]=32'h02310233;
    dut.ram.mem.mem_ext.Memory[4]=32'h1040a023;
    dut.ram.mem.mem_ext.Memory[5]=32'h1000a283;
    dut.ram.mem.mem_ext.Memory[6]=32'hfe429ee3;
    dut.ram.mem.mem_ext.Memory[7]=32'h20008337;
    dut.ram.mem.mem_ext.Memory[8]=32'h00532023;
    dut.ram.mem.mem_ext.Memory[9]=32'h00032383;
    dut.ram.mem.mem_ext.Memory[10]=32'hfe439ee3;
    dut.ram.mem.mem_ext.Memory[11]=32'h00100437;
    dut.ram.mem.mem_ext.Memory[12]=32'h00742023;
    dut.ram.mem.mem_ext.Memory[13]=32'h0000006f;
    repeat(5) @(negedge clock);
    reset=0; time_reset=0;
    repeat(6000) begin
      @(negedge clock);
      if (finisher_finished === 1'b1) begin
        if (dut.ram.mem.mem_ext.Memory[64] !== 42 || uart16550_txd !== 1 || clint_timer_interrupt !== 0) $fatal(1,"bad state");
        $display("BEHAVIOR_PASS"); $finish;
      end
    end
    $fatal(1,"tile did not finish");
  end
endmodule
"#;

const TB: &str = r#"
module tb;
  reg clock=0, reset=1, time_reset=1;
  wire uart16550_txd, finisher_finished, clint_timer_interrupt;
  wire ram_req_valid, ram_req_bits_wen, ram_req_bits_id, ram_resp_ready;
  wire [31:0] ram_req_bits_addr, ram_req_bits_wdata;
  wire [3:0] ram_req_bits_wstrb;
  wire [5:0] ram_req_bits_user;
  reg ram_resp_valid=0, ram_resp_bits_id;
  reg [31:0] ram_resp_bits_data;
  reg [5:0] ram_resp_bits_user;
  reg [31:0] mem [0:255];
  integer ticks=0;
  wire ram_req_ready = !reset && !ram_resp_valid && ticks%5 != 0;
  wire [7:0] index = ram_req_bits_addr[9:2];
  NzeaTile dut(.*);
  always #5 clock=!clock;
  always @(posedge clock) begin
    ticks <= ticks+1;
    if (ram_resp_ready) ram_resp_valid <= 0;
    if (ram_req_valid && ram_req_ready) begin
      if (ram_req_bits_addr[31:10] !== 22'h200000) $fatal(1,"unexpected RAM request %h",ram_req_bits_addr);
      if (ram_req_bits_wen) begin
        if (index !== 64 || ram_req_bits_wdata !== 42 || ram_req_bits_wstrb !== 15) $fatal(1,"bad store");
        mem[index] <= ram_req_bits_wdata;
      end
      ram_resp_valid <= 1;
      ram_resp_bits_id <= ram_req_bits_id;
      ram_resp_bits_user <= ram_req_bits_user;
      ram_resp_bits_data <= mem[index];
    end
  end
  initial begin
    mem[0]=32'h00000097; // auipc x1,0
    mem[1]=32'h00600113; // addi x2,x0,6
    mem[2]=32'h00700193; // addi x3,x0,7
    mem[3]=32'h02310233; // mul x4,x2,x3
    mem[4]=32'h1040a023; // sw x4,256(x1)
    mem[5]=32'h1000a283; // lw x5,256(x1)
    mem[6]=32'hfe429ee3; // bne x5,x4,-4
    mem[7]=32'h20008337; // lui x6,0x20008
    mem[8]=32'h00532023; // sw x5,0(x6)
    mem[9]=32'h00032383; // lw x7,0(x6)
    mem[10]=32'hfe439ee3; // bne x7,x4,-4
    mem[11]=32'h00100437; // lui x8,0x100
    mem[12]=32'h00742023; // sw x7,0(x8)
    mem[13]=32'h0000006f;
    repeat(5) @(negedge clock);
    reset=0; time_reset=0;
    repeat(3000) begin
      @(negedge clock);
      if (finisher_finished === 1'b1) begin
        if (mem[64] !== 42 || uart16550_txd !== 1 || clint_timer_interrupt !== 0) $fatal(1,"bad state");
        $display("BEHAVIOR_PASS"); $finish;
      end
    end
    $fatal(1,"tile did not finish");
  end
endmodule
"#;
