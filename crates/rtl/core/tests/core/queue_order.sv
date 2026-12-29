module queue_order #(
    parameter integer XLEN = 32, DEPTH = 4, DU = 6, OP_WIDTH = 1, LOAD = -1, MEM = -1,
    parameter integer LB = -1, LBU = -1, LH = -1, LHU = -1
);
    localparam integer TAGS = 1 << (DU - 1);
    reg clock = 0, reset_n = 0, flush = 0;
    always #5 clock = ~clock;
    reg issue = 0, pop = 0, reply = 0;
    reg [DU-1:0] response_tag;
    reg [XLEN-1:0] response_data;
    reg [4:0] rd;
    reg [OP_WIDTH-1:0] op = LOAD;
    wire ready, req, take, retire;
    wire [DU-1:0] tag;
    reg [XLEN-1:0] base = 256, offset = 0;
    reg bus_ready = 1;
    wire [XLEN-1:0] data, addr;
    wire mmio;
    wire [4:0] dest;
    integer i;

    Back dut (
        .clock(clock), .reset_n(reset_n), .flush_valid(flush), .flush_next_pc(XLEN'(0)),
        .moved_ready(ready), .moved_valid(issue), .moved_bits_rd_index(rd),
        .moved_bits_backend(MEM[0]), .moved_bits_op(op),
        .moved_bits_src_0(base), .moved_bits_src_1(offset), .moved_bits_next_pc(XLEN'(4)),
        .mem_offset(offset[11:0]),
        .dbus_req_valid(req), .dbus_req_ready(bus_ready), .dbus_req_bits_user(tag), .dbus_req_bits_addr(addr),
        .retire_bits_is_mmio(mmio),
        .dbus_resp_valid(reply), .dbus_resp_ready(take), .dbus_resp_bits_user(response_tag),
        .dbus_resp_bits_data(response_data), .dbus_resp_bits_id(1'b0),
        .retire_ready(pop), .retire_valid(retire), .retire_bits_rd_index(dest), .retire_bits_data(data)
    );

    task automatic cycle(input integer request, input integer result, input [XLEN-1:0] expected);
        begin
            @(posedge clock);
            if (issue && ready !== 1) $fatal(1, "unexpected issue stall at %0t", $time);
            if (reply && take !== 1) $fatal(1, "response refused at %0t", $time);
            if (req !== (request >= 0) || (req && tag !== request))
                $fatal(1, "at %0t expected request %0d, got valid=%b tag=%d", $time, request, req, tag);
            if (retire !== (result >= 0) || (retire && (dest !== result[4:0] || data !== expected)))
                $fatal(1, "at %0t expected x%0d=%h, got valid=%b x%0d=%h", $time, result, expected, retire, dest, data);
            @(negedge clock);
            issue = 0;
            reply = 0;
            pop = 0;
        end
    endtask

    task automatic tick(input integer request = -1, input integer result = -1);
        cycle(request, result, 100 + result);
    endtask

    task automatic load(input integer index);
        begin
            rd = index;
            issue = 1;
            tick();
        end
    endtask

    task automatic answer(input integer index, input integer result = -1);
        begin
            response_tag = index % TAGS;
            response_data = 100 + (result < 0 ? index : result);
            reply = 1;
            tick();
        end
    endtask

    task automatic consume(input integer index, input integer request = -1);
        begin
            pop = 1;
            tick(request, index);
        end
    endtask

    task automatic lane_load(input integer index, input integer opcode, input integer lane);
        begin
            op = opcode;
            offset = lane - 1;
            load(index);
            tick(index);
        end
    endtask

    task automatic check_writer(input bit available);
        begin
            if (dut.forward_arf_offers_1_valid !== 0 || dut.forward_arf_offers_2_valid !== 1 ||
                dut.forward_arf_offers_2_index !== 5 || dut.forward_arf_offers_2_armed !== available ||
                (available && dut.forward_arf_offers_2_data !== 137))
                $fatal(1, "wrong x5 producer at %0t", $time);
        end
    endtask

    initial begin
        if (LOAD < 0 || MEM < 0 || LB < 0 || LBU < 0 || LH < 0 || LHU < 0) $fatal(1, "missing memory encoding");
        repeat (3) @(negedge clock);
        reset_n = 1;
        load(5);
        tick(0);
        if (dut.forward_arf_offers_1_valid !== 1 || dut.forward_arf_offers_1_index !== 5)
            $fatal(1, "missing x5 producer after allocation");
        flush = 1;
        tick();
        flush = 0;
        if (dut.forward_arf_offers_1_valid !== 0) $fatal(1, "flushed producer still visible");

        for (i = 1; i <= DEPTH; i = i + 1) begin
            load(i);
            tick(i);
        end
        load(DEPTH + 1);
        for (i = DEPTH; i > 0; i = i - 1) answer(i);
        tick(-1, 1);
        consume(1, DEPTH + 1);
        for (i = 2; i <= DEPTH; i = i + 1) consume(i);
        answer(DEPTH + 1);
        consume(DEPTH + 1);

        for (i = DEPTH + 2; i < TAGS - 1; i = i + 1) begin
            load(i);
            tick(i);
            answer(i);
            consume(i);
        end
        load(TAGS - 1);
        tick(TAGS - 1);
        load(TAGS);
        repeat (3) tick();
        answer(0);
        tick(0);
        answer(TAGS);
        answer(TAGS - 1);
        consume(TAGS - 1);
        consume(TAGS);
        repeat (3) tick();
        load(5);
        tick(1);
        load(5);
        tick(2);
        check_writer(0);
        answer(2, 37);
        check_writer(1);
        answer(1, 5);
        check_writer(1);
        consume(5);
        check_writer(1);
        consume(37);
        if (dut.forward_arf_offers_2_valid !== 0) $fatal(1, "retired producer still visible");
        tick();
        base = 'hff808;
        offset = -2048;
        load(6);
        base = 'hffff8;
        offset = 8;
        rd = 7;
        issue = 1;
        if (addr !== 'hff008) $fatal(1, "load operands changed before acceptance");
        tick(3);
        base = 256;
        offset = 0;
        tick();
        answer(3, 6);
        consume(6);
        bus_ready = 0;
        repeat (2) begin
            tick(4);
            if (addr !== 'h100000) $fatal(1, "MMIO address changed under backpressure");
        end
        bus_ready = 1;
        tick(4);
        answer(4, 7);
        if (mmio !== 1) $fatal(1, "missing MMIO retirement flag");
        consume(7);
        if (DEPTH >= 4) begin
            base = 257;
            lane_load(5, LBU, 0);
            flush = 1;
            tick();
            flush = 0;
            lane_load(6, LB, 1);
            lane_load(7, LHU, 0);
            lane_load(8, LH, XLEN / 8 - 2);
            lane_load(9, LBU, XLEN / 8 - 1);
            answer(5);
            for (i = 9; i >= 6; i = i - 1) begin
                response_tag = i;
                response_data = (XLEN'(32'h80ff0000) << (XLEN - 32)) | XLEN'(16'h8523);
                reply = 1;
                tick();
            end
            pop = 1; cycle(-1, 6, -XLEN'(123));
            pop = 1; cycle(-1, 7, XLEN'(16'h8523));
            pop = 1; cycle(-1, 8, -XLEN'(32513));
            pop = 1; cycle(-1, 9, XLEN'(128));
            tick();
        end
        $display("QUEUE_ORDER PASS depth=%0d", DEPTH);
        $finish;
    end
endmodule
