module fetch_bypass_tb;
    bit clock, reset_n, fetch, fetchTake, dataReq, ramReply;
    always #5 clock = !clock;

    logic [31:0] fetchAddr = 32'h80000000;
    logic [23:0] fetchUser = 24'h123456;
    logic fetchId = 1'b1;
    logic [31:0] ramData = 32'h11110000;
    logic [23:0] ramUser = 24'h100000;
    logic ramId = 1'b0;

    wire fetchReady, fetchValid, ramReqValid, ramRespReady;
    wire [31:0] fetchData;
    wire [23:0] fetchRespUser;
    wire fetchRespId;
    wire dataReady, dataValid;
    wire [31:0] dataData;
    wire [23:0] dataRespUser;
    wire dataRespId;
    wire uartReqValid;

    LiteBusCrossbar dut(
        .clock(clock), .reset_n(reset_n),
        .ins_0_req_valid(fetch), .ins_0_req_ready(fetchReady),
        .ins_0_req_bits_addr(fetchAddr), .ins_0_req_bits_wdata(32'b0),
        .ins_0_req_bits_wen(1'b0), .ins_0_req_bits_wstrb(4'b0),
        .ins_0_req_bits_user(fetchUser), .ins_0_req_bits_id(fetchId),
        .ins_0_resp_valid(fetchValid), .ins_0_resp_ready(fetchTake),
        .ins_0_resp_bits_data(fetchData), .ins_0_resp_bits_user(fetchRespUser),
        .ins_0_resp_bits_id(fetchRespId),
        .ins_1_req_valid(dataReq), .ins_1_req_ready(dataReady),
        .ins_1_req_bits_addr(32'h80000000), .ins_1_req_bits_wdata(32'b0),
        .ins_1_req_bits_wen(1'b0), .ins_1_req_bits_wstrb(4'b0),
        .ins_1_req_bits_user(24'b0), .ins_1_req_bits_id(1'b0),
        .ins_1_resp_valid(dataValid), .ins_1_resp_ready(1'b1),
        .ins_1_resp_bits_data(dataData), .ins_1_resp_bits_user(dataRespUser),
        .ins_1_resp_bits_id(dataRespId),
        .outs_0_req_valid(ramReqValid), .outs_0_req_ready(1'b1),
        .outs_0_resp_valid(ramReply), .outs_0_resp_ready(ramRespReady),
        .outs_0_resp_bits_data(ramData), .outs_0_resp_bits_user(ramUser),
        .outs_0_resp_bits_id(ramId),
        .outs_1_req_valid(uartReqValid), .outs_1_req_ready(1'b1),
        .outs_1_resp_valid(1'b0), .outs_1_resp_bits_data(32'b0),
        .outs_1_resp_bits_user(24'b0), .outs_1_resp_bits_id(1'b0));

    task automatic expect_reply(input [31:0] data, input [23:0] user, input bit id);
        if (fetchValid !== 1'b1)
            $fatal(1, "fetch response missing at %t", $time);
        if ({fetchData, fetchRespUser, fetchRespId} !== {data, user, id})
            $fatal(1, "fetch response mismatch at %t: data=%h user=%h id=%b", $time, fetchData, fetchRespUser,
                fetchRespId);
    endtask

    initial begin
        fetch = 0;
        fetchTake = 0;
        dataReq = 0;
        ramReply = 0;
        reset_n = 0;
        repeat (2) @(negedge clock);
        reset_n = 1;

        fetch = 1;
        fetchTake = 1;
        fetchAddr = 32'h80000000;
        @(posedge clock);
        if ({fetchReady, ramReqValid, fetchValid} !== 3'b110) $fatal(1, "first fetch handshake at %t", $time);
        for (int i = 0; i < 3; i++) begin
            @(negedge clock);
            ramReply = 1;
            ramData = 32'h11110000 + i;
            ramUser = 24'h100000 + i;
            ramId = i[0];
            fetchAddr += 4;
            @(posedge clock);
            expect_reply(32'h11110000 + i, 24'h100000 + i, i[0]);
            if ({fetchReady, ramReqValid, ramRespReady} !== 3'b111) $fatal(1, "fetch stream stalled at %t", $time);
        end
        @(negedge clock);
        fetch = 0;
        ramReply = 1;
        ramData = 32'h11110003;
        ramUser = 24'h100003;
        ramId = 1;
        @(posedge clock);
        expect_reply(32'h11110003, 24'h100003, 1);
        @(negedge clock);
        ramReply = 0;
        @(posedge clock);
        if (fetchValid !== 0) $fatal(1, "fetch reply duplicated at %t", $time);

        @(negedge clock);
        fetch = 1;
        fetchTake = 0;
        fetchAddr = 32'h80000000;
        fetchUser = 24'h200001;
        fetchId = 0;
        @(posedge clock);
        if (!fetchReady) $fatal(1, "stalled fetch request at %t", $time);
        @(negedge clock);
        fetchAddr = 32'h10000000;
        fetchUser = 24'h5510ee;
        fetchId = 1;
        ramReply = 1;
        ramData = 32'h22220001;
        ramUser = 24'h200001;
        ramId = 0;
        @(posedge clock);
        if ({ramRespReady, fetchReady, uartReqValid} !== 3'b100) $fatal(1, "miss overtook RAM reply at %t", $time);
        expect_reply(32'h22220001, 24'h200001, 0);
        @(negedge clock);
        ramReply = 0;
        ramData = 32'hdeadc0de;
        ramUser = 24'hfedcba;
        ramId = 1;
        @(posedge clock);
        if ({fetchReady, uartReqValid, ramReqValid} !== 3'b100) $fatal(1, "miss not queued behind RAM at %t", $time);
        expect_reply(32'h22220001, 24'h200001, 0);
        @(negedge clock);
        fetch = 0;
        fetchTake = 1;
        @(posedge clock);
        expect_reply(32'h22220001, 24'h200001, 0);
        @(posedge clock);
        expect_reply(32'h0, 24'h5510ee, 1);
        @(negedge clock);
        fetchTake = 0;
        @(posedge clock);
        if (fetchValid !== 0) $fatal(1, "captured fetch reply duplicated at %t", $time);

        @(negedge clock);
        fetch = 1;
        fetchTake = 1;
        fetchAddr = 32'h10000000;
        fetchUser = 24'h5a5a5a;
        fetchId = 1;
        ramReply = 1;
        ramData = 32'hffff0000;
        ramUser = 24'h00d00d;
        ramId = 0;
        @(posedge clock);
        if ({fetchReady, fetchValid, uartReqValid, ramReqValid} !== 4'b1000) $fatal(1, "miss handshake at %t", $time);
        if (ramRespReady !== 0) $fatal(1, "stray RAM reply consumed at %t", $time);
        @(negedge clock);
        fetch = 0;
        ramData = 32'hcafebabe;
        ramUser = 24'h0bad0d;
        ramId = 1;
        @(posedge clock);
        expect_reply(32'h0, 24'h5a5a5a, 1);
        @(negedge clock);
        ramReply = 0;
        @(posedge clock);
        if (fetchValid !== 0) $fatal(1, "miss reply duplicated at %t", $time);

        @(negedge clock);
        fetchTake = 1;
        fetch = 0;
        dataReq = 1;
        fetchAddr = 32'h80000000;
        fetchUser = 24'h0f0f0f;
        fetchId = 1;
        @(posedge clock);
        if (!dataReady) $fatal(1, "data request not granted at %t", $time);
        @(negedge clock);
        dataReq = 0;
        fetch = 1;
        fetchAddr = 32'h80000004;
        ramReply = 1;
        ramData = 32'hd1d10001;
        ramUser = 24'h1d1d1d;
        ramId = 0;
        @(posedge clock);
        if (fetchValid !== 0) $fatal(1, "data reply leaked to fetch at %t", $time);
        if (!fetchReady) $fatal(1, "second fetch blocked at %t", $time);
        if (!ramRespReady) $fatal(1, "RAM reply blocked at %t", $time);
        @(negedge clock);
        fetch = 0;
        ramReply = 1;
        ramData = 32'hd2d20002;
        ramUser = 24'h2d2d2d;
        ramId = 1;
        @(posedge clock);
        expect_reply(32'hd2d20002, 24'h2d2d2d, 1);
        if ({dataValid, dataData, dataRespUser, dataRespId} !== {1'b1, 32'hd1d10001, 24'h1d1d1d, 1'b0})
            $fatal(1, "data reply mismatch at %t", $time);
        @(negedge clock);
        ramReply = 0;
        @(posedge clock);
        if (fetchValid !== 0 || dataValid !== 0) $fatal(1, "duplicate reply at %t", $time);
        $display("FETCH_BYPASS: PASS");
        $finish;
    end
endmodule
