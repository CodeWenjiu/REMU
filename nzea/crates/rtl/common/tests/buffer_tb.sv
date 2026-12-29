module buffer_tb;
    bit clock, reset_n, flush, issue, accept, reply, take;
    always #5 clock = !clock;
    bit [39:0] request = 40'h123456789a, response = 40'hfedcba9876;
    wire reqReady, reqValid, respReady, respValid, inReady, outValid;
    wire [39:0] reqOut, respOut;
    wire [31:0] outBits;

    BusPipeTest_w32 dut(
        .clock(clock), .reset_n(reset_n), .flush_valid(flush), .flush_next_pc(32'b0),
        .ibus_req_valid(issue), .ibus_req_ready(reqReady), .ibus_req_bits_addr(request[39:8]),
        .ibus_req_bits_user(request[7:4]), .ibus_req_bits_id(request[3:0]),
        .fabric_req_valid(reqValid), .fabric_req_ready(accept), .fabric_req_bits_addr(reqOut[39:8]),
        .fabric_req_bits_user(reqOut[7:4]), .fabric_req_bits_id(reqOut[3:0]),
        .fabric_resp_valid(reply), .fabric_resp_ready(respReady), .fabric_resp_bits_data(response[39:8]),
        .fabric_resp_bits_user(response[7:4]), .fabric_resp_bits_id(response[3:0]),
        .ibus_resp_valid(respValid), .ibus_resp_ready(take), .ibus_resp_bits_data(respOut[39:8]),
        .ibus_resp_bits_user(respOut[7:4]), .ibus_resp_bits_id(respOut[3:0]),
        .in_valid(reply), .in_ready(inReady), .in_bits(response[39:8]),
        .out_valid(outValid), .out_ready(take), .out_bits(outBits));

    logic [39:0] requests[$], responses[$];
    bit occupied;
    logic [31:0] held;

    task automatic step(input bit sendReq, getReq, sendResp, getResp, redirect);
        logic [39:0] consumed;
        @(negedge clock);
        reset_n = 1;
        {issue, accept, reply, take, flush} = {sendReq, getReq, sendResp, getResp, redirect};
        @(posedge clock);
        if (reqReady !== (requests.size() < 2) || reqValid !== (requests.size() > 0))
            $fatal(1, "request handshake at %t", $time);
        if (reqValid && reqOut !== requests[0]) $fatal(1, "request order at %t", $time);
        if (reqValid && accept) consumed = requests.pop_front();
        if (issue && reqReady) requests.push_back(request);
        if (flush) requests.delete();

        if (respReady !== (responses.size() < 2)) $fatal(1, "response ready at %t", $time);
        if (reply && respReady) responses.push_back(response);
        if (respValid !== (responses.size() > 0)) $fatal(1, "response valid at %t", $time);
        if (respValid && respOut !== responses[0]) $fatal(1, "response order at %t", $time);
        if (respValid && take) consumed = responses.pop_front();

        if (inReady !== (!occupied || take) || outValid !== (occupied && !flush))
            $fatal(1, "pipeline handshake at %t", $time);
        if (outValid && outBits !== held) $fatal(1, "pipeline payload at %t", $time);
        if (inReady) begin
            occupied = reply;
            held = response[39:8];
        end
        if (flush) occupied = 0;
        #1;
        request += 40'h1014215331;
        response += 40'h42316712a3;
    endtask

    initial begin
        bit [31:0] rng = 32'h8d97f6ab;
        repeat (2) @(posedge clock);
        step(1, 0, 1, 1, 0);
        step(1, 0, 1, 0, 0);
        step(1, 0, 1, 0, 0);
        step(1, 1, 1, 1, 1);
        step(1, 1, 1, 1, 0);
        step(1, 1, 0, 1, 0);
        for (int i = 0; i < 1024; i++) begin
            step(i[0], i[1], i[2], i[3], i[4]);
            step(i[5], i[6], i[7], i[8], i[9]);
        end
        step(1, 0, 1, 0, 0);
        step(1, 0, 1, 0, 0);
        @(negedge clock);
        reset_n = 0;
        @(posedge clock);
        requests.delete();
        responses.delete();
        occupied = 0;
        step(0, 1, 0, 1, 0);
        repeat (4096) begin
            rng = {rng[30:0], rng[31] ^ rng[21] ^ rng[1] ^ rng[0]};
            step(rng[2], rng[9], rng[14], rng[17], &rng[31:28]);
        end
        repeat (3) step(0, 1, 0, 1, 0);
        $display("BUFFER: PASS");
        $finish;
    end
endmodule
