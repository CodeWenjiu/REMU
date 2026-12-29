`timescale 1ns/1ps

module clint_irq #(
    parameter integer CLOCK_MHZ = 140,
    parameter integer TIME_MHZ = 10
);

localparam [31:0] BASE = 32'h02000000;
localparam [31:0] CMP_LO = 32'h00004000;
localparam [31:0] CMP_HI = 32'h00004004;
localparam [31:0] MTIME_LO = 32'h0000BFF8;
localparam [31:0] MTIME_HI = 32'h0000BFFC;
localparam real HALF_PERIOD_NS = 500.0 / CLOCK_MHZ;

reg clock;
reg resetN;
reg timeResetN;
reg bus_req_valid;
wire bus_req_ready;
reg [31:0] bus_req_bits_addr;
reg [31:0] bus_req_bits_wdata;
reg bus_req_bits_wen;
reg [3:0] bus_req_bits_wstrb;
reg bus_req_bits_id;
reg bus_resp_ready;
wire bus_resp_valid;
wire [31:0] bus_resp_bits_data;
wire bus_resp_bits_id;
wire boundary_timer_interrupt;

reg [63:0] model_edges;
reg [63:0] model_mtime;
reg [63:0] model_mtimecmp;
reg [31:0] model_read_expect;
reg next_id;
integer errors;

Clint dut (
    .clock(clock),
    .resetN(resetN),
    .timeResetN(timeResetN),
    .bus_req_ready(bus_req_ready),
    .bus_req_valid(bus_req_valid),
    .bus_req_bits_addr(bus_req_bits_addr),
    .bus_req_bits_wdata(bus_req_bits_wdata),
    .bus_req_bits_wen(bus_req_bits_wen),
    .bus_req_bits_wstrb(bus_req_bits_wstrb),
    .bus_req_bits_user(4'h0),
    .bus_req_bits_id(bus_req_bits_id),
    .bus_resp_ready(bus_resp_ready),
    .bus_resp_valid(bus_resp_valid),
    .bus_resp_bits_data(bus_resp_bits_data),
    .bus_resp_bits_user(),
    .bus_resp_bits_id(bus_resp_bits_id),
    .boundary_timer_interrupt(boundary_timer_interrupt)
);

function automatic [63:0] mtime_at(input [63:0] edges);
    reg [63:0] scaled;
    begin
        scaled = edges * TIME_MHZ;
        mtime_at = scaled / CLOCK_MHZ;
    end
endfunction

function automatic [31:0] read_map(input [31:0] addr, input [63:0] mt, input [63:0] cmp);
    begin
        case (addr)
            BASE + CMP_LO: read_map = cmp[31:0];
            BASE + CMP_HI: read_map = cmp[63:32];
            BASE + MTIME_LO: read_map = mt[31:0];
            BASE + MTIME_HI: read_map = mt[63:32];
            default: read_map = 32'h0;
        endcase
    end
endfunction

task automatic check(input cond, input [8*96-1:0] msg);
    begin
        if (cond !== 1'b1) begin
            $display("CLINT_IRQ FAIL: %0s at time %0t", msg, $time);
            errors = errors + 1;
            if (errors >= 10)
                $fatal(1, "CLINT_IRQ FAIL: too many errors");
        end
    end
endtask

always @(posedge clock) begin
    if (!timeResetN) begin
        model_edges <= 64'd0;
        model_mtime <= 64'd0;
        model_mtimecmp <= 64'hFFFFFFFFFFFFFFFF;
    end else begin
        model_edges <= model_edges + 64'd1;
        model_mtime <= mtime_at(model_edges + 64'd1);
        if (bus_req_valid && bus_req_ready && bus_req_bits_wen) begin
            if (bus_req_bits_addr == BASE + CMP_LO)
                model_mtimecmp <= {model_mtimecmp[63:32], bus_req_bits_wdata};
            else if (bus_req_bits_addr == BASE + CMP_HI)
                model_mtimecmp <= {bus_req_bits_wdata, model_mtimecmp[31:0]};
        end
    end
    if (bus_req_valid && bus_req_ready && !bus_req_bits_wen)
        model_read_expect <= read_map(bus_req_bits_addr, model_mtime, model_mtimecmp);
end

always @(posedge clock) begin
    #1;
    check(
        boundary_timer_interrupt === (model_mtime >= model_mtimecmp),
        "timer interrupt does not match reference at rising edge"
    );
end

initial begin
    clock = 1'b0;
    forever #(HALF_PERIOD_NS) clock = ~clock;
end

task automatic bus_now(
    input [31:0] offset,
    input [31:0] wdata,
    input wen,
    input integer stall,
    input integer expect_irq,
    output [31:0] rdata
);
    reg [31:0] held;
    reg expected_id;
    begin
        check(bus_req_ready === 1'b1, "bus not ready at request start");
        bus_req_valid = 1'b1;
        bus_req_bits_addr = BASE + offset;
        bus_req_bits_wdata = wdata;
        bus_req_bits_wen = wen;
        bus_req_bits_wstrb = 4'hF;
        bus_req_bits_id = next_id;
        expected_id = next_id;
        next_id = ~next_id;
        @(posedge clock);
        while (!bus_req_ready)
            @(posedge clock);
        #1;
        bus_req_valid = 1'b0;
        check(bus_resp_valid === 1'b1, "response missing after request accept");
        check(bus_resp_bits_id === expected_id, "response id mismatch");
        if (expect_irq >= 0)
            check(
                boundary_timer_interrupt === (expect_irq != 0),
                "tick-aligned interrupt not immediate"
            );
        held = bus_resp_bits_data;
        bus_resp_ready = 1'b0;
        repeat (stall) begin
            check(bus_resp_valid === 1'b1, "response valid dropped under backpressure");
            check(bus_resp_bits_data === held, "response data changed under backpressure");
            check(bus_resp_bits_id === expected_id, "response id changed under backpressure");
            @(posedge clock);
            #1;
        end
        check(bus_resp_valid === 1'b1, "response valid dropped before handshake");
        check(bus_resp_bits_data === held, "response data changed before handshake");
        rdata = bus_resp_bits_data;
        bus_resp_ready = 1'b1;
        @(posedge clock);
        #1;
        bus_resp_ready = 1'b0;
        check(bus_resp_valid === 1'b0, "response valid stuck after handshake");
        if (!wen)
            check(rdata === model_read_expect, "read data mismatch");
    end
endtask

task automatic bus_xfer(
    input [31:0] offset,
    input [31:0] wdata,
    input wen,
    input integer stall,
    output [31:0] rdata
);
    begin
        @(negedge clock);
        bus_now(offset, wdata, wen, stall, -1, rdata);
    end
endtask

task automatic bus_write(input [31:0] offset, input [31:0] wdata, input integer stall);
    reg [31:0] unused;
    begin
        bus_xfer(offset, wdata, 1'b1, stall, unused);
    end
endtask

task automatic bus_read(input [31:0] offset, input integer stall, output [31:0] rdata);
    begin
        bus_xfer(offset, 32'h0, 1'b0, stall, rdata);
    end
endtask

task automatic bus_write_cmp_low_at_tick(input [31:0] delta);
    reg [31:0] unused;
    reg [63:0] next_mtime;
    begin
        @(negedge clock);
        while (mtime_at(model_edges + 64'd1) == mtime_at(model_edges))
            @(negedge clock);
        next_mtime = mtime_at(model_edges + 64'd1);
        bus_now(
            CMP_LO,
            next_mtime[31:0] + delta,
            1'b1,
            0,
            delta == 0 ? 1 : 0,
            unused
        );
    end
endtask

initial begin
    resetN = 1'b0;
    timeResetN = 1'b0;
    bus_req_valid = 1'b0;
    bus_req_bits_addr = 32'h0;
    bus_req_bits_wdata = 32'h0;
    bus_req_bits_wen = 1'b0;
    bus_req_bits_wstrb = 4'h0;
    bus_req_bits_id = 1'b0;
    bus_resp_ready = 1'b0;
    next_id = 1'b0;
    errors = 0;

    repeat (4) @(posedge clock);
    @(negedge clock);
    resetN = 1'b1;
    timeResetN = 1'b1;
end

initial begin
    #(HALF_PERIOD_NS * 10000.0);
    $fatal(1, "CLINT_IRQ FAIL: timeout");
end

initial begin : main
    reg [31:0] r;
    reg [63:0] deadline;
    reg [63:0] pre_cmp;
    reg [63:0] pre_mtime;
    reg [63:0] old_mtime;
    integer timeout;

    wait (resetN === 1'b1 && timeResetN === 1'b1);

    bus_read(CMP_LO, 0, r);
    check(r == 32'hFFFFFFFF, "reset compare low");
    bus_read(CMP_HI, 0, r);
    check(r == 32'hFFFFFFFF, "reset compare high");
    bus_read(32'h0, 0, r);
    bus_read(CMP_LO + 1, 2, r);
    bus_read(CMP_HI + 32'h10000, 0, r);
    bus_write(CMP_LO + 32'h10000, 32'h0, 0);
    bus_write(CMP_HI + 2, 32'h0, 0);
    bus_read(CMP_LO, 0, r);
    bus_read(CMP_HI, 0, r);
    bus_read(MTIME_HI, 0, r);
    check(r == 32'h0, "reset time high");
    bus_read(MTIME_LO, 0, r);

    bus_write(CMP_LO, 32'hFFFFFFFE, 0);
    bus_read(CMP_LO, 0, r);
    check(r == 32'hFFFFFFFE, "low half write");
    bus_read(CMP_HI, 0, r);
    check(r == 32'hFFFFFFFF, "high half preserved by low write");
    bus_write(CMP_HI, 32'h00000000, 0);
    bus_read(CMP_HI, 0, r);
    check(r == 32'h00000000, "high half write");
    bus_read(CMP_LO, 0, r);
    check(r == 32'hFFFFFFFE, "low half preserved by high write");
    check(boundary_timer_interrupt === 1'b0, "interrupt active before deadline");

    bus_write_cmp_low_at_tick(32'd0);
    check(boundary_timer_interrupt === 1'b1, "tick-aligned write did not raise interrupt");
    bus_write_cmp_low_at_tick(32'd1);

    @(negedge clock);
    deadline = model_mtime + 64'd12;
    bus_write(CMP_HI, deadline[63:32], 0);
    bus_write(CMP_LO, deadline[31:0], 0);
    check(boundary_timer_interrupt === 1'b0, "interrupt active before scheduled deadline");
    timeout = 0;
    while (boundary_timer_interrupt !== 1'b1 && timeout < 1000) begin
        @(posedge clock);
        #1;
        timeout = timeout + 1;
    end
    check(boundary_timer_interrupt === 1'b1, "scheduled deadline did not fire");

    bus_read(MTIME_LO, 20, r);
    bus_write(CMP_LO, 32'h00010000, 2);
    check(boundary_timer_interrupt === 1'b0, "interrupt active after reloading compare");

    pre_mtime = model_mtime;
    pre_cmp = model_mtimecmp;
    @(negedge clock);
    resetN = 1'b0;
    repeat (3) @(posedge clock);
    @(negedge clock);
    resetN = 1'b1;

    bus_read(CMP_LO, 0, r);
    check(r == pre_cmp[31:0], "compare low changed across resetN");
    bus_read(CMP_HI, 0, r);
    check(r == pre_cmp[63:32], "compare high changed across resetN");
    bus_read(MTIME_LO, 0, r);
    check({32'h0, r} >= pre_mtime, "time reset by resetN");
    bus_read(MTIME_HI, 0, r);
    check(r == 32'h0, "time high changed across resetN");

    old_mtime = model_mtime;
    @(negedge clock);
    timeResetN = 1'b0;
    repeat (3) @(posedge clock);
    @(negedge clock);
    timeResetN = 1'b1;

    bus_read(CMP_LO, 0, r);
    check(r == 32'hFFFFFFFF, "timeResetN did not clear compare low");
    bus_read(CMP_HI, 0, r);
    check(r == 32'hFFFFFFFF, "timeResetN did not clear compare high");
    bus_read(MTIME_HI, 0, r);
    check(r == 32'h0, "timeResetN left time high");
    bus_read(MTIME_LO, 0, r);
    check({32'h0, r} < old_mtime, "timeResetN did not clear time");

    if (errors == 0) begin
        $display("CLINT_IRQ PASS");
        $finish;
    end else begin
        $fatal(1, "CLINT_IRQ FAIL: %0d errors", errors);
    end
end

endmodule
