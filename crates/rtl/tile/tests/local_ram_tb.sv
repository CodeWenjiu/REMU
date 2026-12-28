module local_ram_tb;
    reg clock = 0, reset_n = 0, req = 0, take = 0, write = 0, id = 0;
    reg [31:0] addr, data;
    reg [3:0] mask;
    localparam UserWidth = 6;
    reg [UserWidth-1:0] tag;
    wire ready, valid, resp_id;
    wire [31:0] result;
    wire [UserWidth-1:0] resp_tag;
    always #5 clock = !clock;
    LocalRam_32_32768 dut(.clock(clock), .reset_n(reset_n), .bus_req_valid(req), .bus_req_ready(ready),
        .bus_req_bits_addr(addr), .bus_req_bits_wdata(data), .bus_req_bits_wstrb(mask), .bus_req_bits_wen(write),
        .bus_req_bits_user(tag), .bus_req_bits_id(id), .bus_resp_valid(valid), .bus_resp_ready(take),
        .bus_resp_bits_data(result), .bus_resp_bits_user(resp_tag), .bus_resp_bits_id(resp_id));
    task automatic check_response(input [31:0] value, input [UserWidth-1:0] user_tag, input response_id);
        if ({valid, result, resp_tag, resp_id} !== {1'b1, value, user_tag, response_id})
            $fatal(1, "unexpected response %b %h %h %b", valid, result, resp_tag, resp_id);
    endtask
    initial begin
        repeat (2) @(negedge clock);
        if (ready !== 0 || valid !== 0) $fatal(1, "reset state");
        reset_n = 1; req = 1; write = 1; mask = 15; data = 'h12345678; addr = 'h7ffc; tag = '1; id = 1;
        @(negedge clock);
        check_response(0, '1, 1);
        take = 1; write = 0; tag = 3; id = 0;
        @(negedge clock);
        take = 0; addr = 0; write = 1; data = 'hbad; tag = 4; id = 1;
        repeat (5) begin
            @(negedge clock);
            if (ready !== 0) $fatal(1, "accepted a request under backpressure");
            check_response('h12345678, 3, 0);
        end
        take = 1;
        @(negedge clock);
        check_response(0, 4, 1);
        reset_n = 0; take = 0; req = 0;
        @(negedge clock);
        if (valid !== 0) $fatal(1, "reset retained a response");
        reset_n = 1; write = 0; req = 1; tag = 5;
        @(negedge clock);
        check_response('hbad, 5, 1);
        take = 1; req = 0;
        @(negedge clock);
        if (valid !== 0) $fatal(1, "duplicate response");
        $display("LocalRam PASS");
        $finish;
    end
endmodule
