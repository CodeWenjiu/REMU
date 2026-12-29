module fetch_order_tb;
    bit clock, reset_n, fetch, take, dataReq, ramReply, localReply, uartReply, dataTake = 1;
    always #5 clock = !clock;
    logic [31:0] addr, ramData, dataAddr = 32'h10000000;
    logic [5:0] dataUser = 6'd3, ramUser = 6'd3, uartUser = 6'd3;
    logic dataId = 1'b1, ramId = 1'b1, uartId = 1'b1;
    wire fetchReady, dataReady, valid, respId, ramReady, localReady, uart, itcm, uartReady, dataValid;
    wire [31:0] result, dataResult;
    wire [5:0] respTag, dataRespUser;
    wire dataRespId;

    LiteBusCrossbar dut(
        .clock(clock), .reset_n(reset_n),
        .ins_0_req_valid(fetch), .ins_0_req_ready(fetchReady), .ins_0_req_bits_addr(addr),
        .ins_0_req_bits_user(6'd3), .ins_0_req_bits_id(1'b1), .ins_0_req_bits_wen(1'b0),
        .ins_0_resp_ready(take), .ins_0_resp_valid(valid), .ins_0_resp_bits_data(result),
        .ins_0_resp_bits_user(respTag), .ins_0_resp_bits_id(respId),
        .ins_1_req_valid(dataReq), .ins_1_req_ready(dataReady), .ins_1_req_bits_addr(dataAddr),
        .ins_1_req_bits_wen(1'b0), .ins_1_req_bits_user(dataUser), .ins_1_req_bits_id(dataId),
        .ins_1_resp_ready(dataTake), .ins_1_resp_valid(dataValid), .ins_1_resp_bits_data(dataResult),
        .ins_1_resp_bits_user(dataRespUser), .ins_1_resp_bits_id(dataRespId),
        .outs_0_req_ready(1'b1), .outs_0_resp_valid(ramReply), .outs_0_resp_ready(ramReady),
        .outs_0_resp_bits_data(ramData), .outs_0_resp_bits_user(ramUser), .outs_0_resp_bits_id(ramId),
        .outs_1_req_ready(1'b1), .outs_1_req_valid(uart), .outs_1_resp_valid(uartReply),
        .outs_1_resp_ready(uartReady), .outs_1_resp_bits_data(32'd44),
        .outs_1_resp_bits_user(uartUser), .outs_1_resp_bits_id(uartId),
        .outs_2_req_ready(1'b1), .outs_2_resp_valid(1'b0),
        .outs_3_req_ready(1'b1), .outs_3_resp_valid(1'b0),
        .outs_4_req_ready(1'b1), .outs_4_resp_valid(1'b0),
        .outs_5_req_ready(1'b1), .outs_5_req_valid(itcm), .outs_5_resp_valid(localReply),
        .outs_5_resp_ready(localReady), .outs_5_resp_bits_data(32'd33),
        .outs_5_resp_bits_user(6'd3), .outs_5_resp_bits_id(1'b1),
        .outs_6_req_ready(1'b1), .outs_6_resp_valid(1'b0));

    task automatic check_reply(input [31:0] word);
        if ({valid, result, respTag, respId} !== {1'b1, word, 6'd3, 1'b1})
            $fatal(1, "expected %h, got valid=%b data=%h tag=%h id=%b", word, valid, result, respTag, respId);
    endtask

    task automatic check_data(input [31:0] word, input [5:0] tag, input id);
        if ({dataValid, dataResult, dataRespUser, dataRespId} !== {1'b1, word, tag, id})
            $fatal(1, "expected data %h tag=%h id=%b, got valid=%b data=%h tag=%h id=%b",
                   word, tag, id, dataValid, dataResult, dataRespUser, dataRespId);
    endtask

    initial begin
        repeat (2) @(negedge clock);
        reset_n = 1; fetch = 1; addr = 'h80000000;
        repeat (2) begin
            @(posedge clock);
            if (fetchReady !== 1) $fatal(1, "same-target fetch stalled");
            @(negedge clock); addr += 4;
        end
        addr = 'h20000000;
        @(posedge clock);
        if (fetchReady !== 0 || itcm !== 0) $fatal(1, "ITCM overtook RAM");
        @(negedge clock); ramReply = 1; ramData = 11;
        @(posedge clock);
        if (ramReady !== 1 || fetchReady !== 0) $fatal(1, "second RAM word still pending");
        check_reply(11);
        @(negedge clock); ramData = 22;
        @(posedge clock);
        if (ramReady !== 1) $fatal(1, "backpressure leaked to RAM");
        check_reply(11);
        @(negedge clock); ramReply = 0;
        @(posedge clock);
        if (fetchReady !== 1 || itcm !== 1) $fatal(1, "ITCM stalled behind queued answers");
        @(negedge clock); addr = 'h10000000;
        @(posedge clock);
        if (fetchReady !== 0 || uart !== 0) $fatal(1, "speculative device access overtook ITCM");
        @(negedge clock); localReply = 1;
        @(posedge clock);
        if (localReady !== 1) $fatal(1, "ITCM reply blocked");
        @(negedge clock); localReply = 0;
        @(posedge clock);
        if (fetchReady !== 1 || uart !== 0) $fatal(1, "device fetch must be a decode miss");
        @(negedge clock); fetch = 0; take = 1; dataReq = 1;
        dataUser = 6'h15; dataId = 1'b0;
        @(posedge clock);
        if (dataReady !== 1 || uart !== 1) $fatal(1, "data access to UART blocked");
        check_reply(11);
        @(negedge clock); dataAddr = 'h80000100; dataUser = 6'h2a; dataId = 1'b1;
        @(posedge clock); check_reply(22);
        if (dataReady !== 1) $fatal(1, "RAM data request stalled");
        @(negedge clock);
        dataAddr = 'h40000000; dataUser = 6'h3f; dataId = 1'b0;
        uartUser = 6'h15; uartId = 1'b0; ramUser = 6'h2a; ramId = 1'b1;
        uartReply = 1; ramReply = 1; ramData = 55; dataTake = 0;
        @(posedge clock); check_reply(33);
        if ({dataReady, ramReady, uartReady, dataValid} !== 4'b0100)
            $fatal(1, "miss or UART overtook RAM reply");
        @(negedge clock); ramReply = 0;
        @(posedge clock); check_reply(0);
        check_data(55, 6'h2a, 1'b1);
        if ({dataReady, uartReady} !== 2'b01) $fatal(1, "UART reply or miss timing");
        @(negedge clock); uartReply = 0;
        @(posedge clock);
        check_data(55, 6'h2a, 1'b1);
        if (dataReady !== 1) $fatal(1, "miss stalled after arrived replies");
        @(negedge clock); dataReq = 0; dataTake = 1;
        @(posedge clock); check_data(55, 6'h2a, 1'b1);
        @(posedge clock); check_data(44, 6'h15, 1'b0);
        @(posedge clock); check_data(0, 6'h3f, 1'b0);
        @(posedge clock);
        if ({dataValid, valid} !== 2'b00) $fatal(1, "duplicate reply");

        @(negedge clock);
        dataAddr = 'h10000000; dataUser = 6'h0c; dataId = 1'b0; dataReq = 1;
        @(posedge clock);
        if (dataReady !== 1 || uart !== 1) $fatal(1, "older UART request stalled");
        @(negedge clock);
        dataAddr = 'h80000100; dataUser = 6'h31; dataId = 1'b1;
        uartUser = 6'h0c; uartId = 1'b0; uartReply = 1;
        @(posedge clock);
        if ({uartReady, dataReady, dataValid} !== 3'b110)
            $fatal(1, "hit stalled behind older reply");
        @(negedge clock); dataReq = 0; uartReply = 0;
        ramUser = 6'h31; ramId = 1'b1; ramReply = 1; ramData = 66;
        @(posedge clock); check_data(44, 6'h0c, 1'b0);
        @(negedge clock);
        ramReply = 0; ramUser = 6'd3; ramId = 1'b1; uartUser = 6'd3; uartId = 1'b1;
        @(posedge clock); check_data(66, 6'h31, 1'b1);
        @(posedge clock);
        if (dataValid !== 0) $fatal(1, "duplicate data reply");

        @(negedge clock); fetch = 1; addr = 'h80000000;
        @(posedge clock);
        if (fetchReady !== 1) $fatal(1, "first RAM fetch stalled");
        for (int i = 1; i <= 12; i++) begin
            @(negedge clock); ramReply = 1; ramData = i; addr += 4; fetch = i != 12;
            @(posedge clock);
            if (ramReady !== 1 || (fetch && fetchReady !== 1)) $fatal(1, "lost a fetch credit");
            check_reply(i);
        end
        @(negedge clock); ramReply = 0;
        @(posedge clock);
        if (valid !== 0) $fatal(1, "bypassed fetch replied twice");
        $display("FetchOrder PASS");
        $finish;
    end
endmodule
