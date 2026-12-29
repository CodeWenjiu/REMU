module int_arith #(parameter integer W = 32);
    localparam integer OPW = (W == 64) ? 15 : 10;
    localparam integer SHW = $clog2(W);
    localparam [W-1:0] ALL = {W{1'b1}};
    localparam [W-1:0] MIN = {1'b1, {(W-1){1'b0}}};
    reg [OPW-1:0] alu_op;
    reg [W-1:0] alu_a, alu_b;
    wire [W-1:0] alu_data, alu_sum;
    reg [7:0] bru_op;
    reg [W-1:0] bru_base, bru_offset, bru_rs1, bru_rs2, bru_pred, bru_fall;
    wire bru_taken, bru_mispredict;
    wire [W-1:0] bru_next, bru_target;
    Alu alu (
        .input_op(alu_op), .input_a(alu_a), .input_b(alu_b),
        .data(alu_data), .sum(alu_sum)
    );
    Bru bru (
        .input_op(bru_op), .input_base(bru_base), .input_offset(bru_offset),
        .input_rs1(bru_rs1), .input_rs2(bru_rs2), .input_predicted(bru_pred),
        .input_fall_through(bru_fall), .input_fall_mismatch(bru_fall != bru_pred), .input_jalr_sum(alu_sum),
        .taken(bru_taken), .mispredict(bru_mispredict),
        .next_pc(bru_next), .target(bru_target)
    );
    task automatic alu_check(input integer op_idx, input [W-1:0] a, b);
        reg [W-1:0] exp; reg [31:0] w; integer shamt;
        begin
            alu_op = 1 << op_idx;
            alu_a = a;
            alu_b = b;
            shamt = b[SHW-1:0];
            exp = 0;
            case (op_idx)
                0: exp = a + b;
                1: exp = a - b;
                2: exp = a & b;
                3: exp = a | b;
                4: exp = a ^ b;
                5: exp = a << shamt;
                6: exp = a >> shamt;
                7: exp = $signed(a) >>> shamt;
                8: if ($signed(a) < $signed(b)) exp = 1;
                9: if (a < b) exp = 1;
                10: begin w = a[31:0] + b[31:0]; exp = $signed(w); end
                11: begin w = a[31:0] - b[31:0]; exp = $signed(w); end
                12: begin w = a[31:0] << b[4:0]; exp = $signed(w); end
                13: begin w = a[31:0] >> b[4:0]; exp = $signed(w); end
                14: begin w = $signed(a[31:0]) >>> b[4:0]; exp = $signed(w); end
            endcase
            #1;
            if (alu_data !== exp)
                $fatal(1, "ALU op=%0d a=%h b=%h got=%h expected=%h", op_idx, a, b, alu_data, exp);
            if (op_idx == 0 && alu_sum !== exp)
                $fatal(1, "ALU sum a=%h b=%h got=%h expected=%h", a, b, alu_sum, exp);
        end
    endtask
    function automatic exp_taken(input [7:0] op, input [W-1:0] a, b);
        begin
            if (op[0] || op[1]) exp_taken = 1;
            else if (op[2]) exp_taken = (a == b);
            else if (op[3]) exp_taken = (a != b);
            else if (op[4]) exp_taken = ($signed(a) < $signed(b));
            else if (op[5]) exp_taken = ($signed(a) >= $signed(b));
            else if (op[6]) exp_taken = (a < b);
            else if (op[7]) exp_taken = (a >= b);
            else exp_taken = 0;
        end
    endfunction
    task automatic bru_check(input [7:0] op, input [W-1:0] base, offset, rs1, rs2, pred, fall);
        reg [W-1:0] raw, tgt, nxt;
        reg tk, mis;
        begin
            bru_op = op; bru_base = base; bru_offset = offset;
            bru_rs1 = rs1; bru_rs2 = rs2; bru_pred = pred; bru_fall = fall;
            alu_op = 1; alu_a = rs1; alu_b = offset;
            #1;
            raw = op[0] ? (rs1 + offset) : (base + offset);
            tgt = {raw[W-1:1], 1'b0};
            tk = exp_taken(op, rs1, rs2);
            nxt = tk ? tgt : fall;
            mis = tk ? (pred != tgt) : (pred != fall);
            if (bru_taken !== tk || bru_target !== tgt || bru_next !== nxt || bru_mispredict !== mis)
                $fatal(1, "BRU op=%b base=%h off=%h rs1=%h rs2=%h pred=%h fall=%h got t=%b tgt=%h nxt=%h mis=%b expected t=%b tgt=%h nxt=%h mis=%b",
                       op, base, offset, rs1, rs2, pred, fall,
                       bru_taken, bru_target, bru_next, bru_mispredict,
                       tk, tgt, nxt, mis);
        end
    endtask
    task automatic bru_case(input [7:0] op, input [W-1:0] base, offset, rs1, rs2, fall);
        reg [W-1:0] raw, tgt, good;
        begin
            raw = op[0] ? (rs1 + offset) : (base + offset);
            tgt = {raw[W-1:1], 1'b0};
            good = exp_taken(op, rs1, rs2) ? tgt : fall;
            bru_check(op, base, offset, rs1, rs2, good, fall);
            bru_check(op, base, offset, rs1, rs2, good ^ 4, fall);
            bru_check(op, base, offset, rs1, rs2, good ^ 1, fall);
        end
    endtask
    reg [W-1:0] E [0:7];
    reg [W-1:0] ra, rb;
    integer i, j, k, n, seed;
    reg [7:0] bop;
    initial begin
        E[0] = 0; E[1] = 1; E[2] = ALL; E[3] = MIN;
        E[4] = 32'h7fffffff; E[5] = 32'h80000000; E[6] = 32'hffffffff;
        E[7] = (W == 64) ? 64'hA5A5A5A55A5A5A5A : 32'hA5A5A5A5;
        for (i = 0; i < 8; i = i + 1)
            for (j = 0; j < 8; j = j + 1)
                for (k = 0; k < OPW; k = k + 1)
                    alu_check(k, E[i], E[j]);
        for (i = 0; i < W; i = i + 1) begin
            alu_check(5, 'h80201357, i);
            alu_check(6, 'h80201357, i);
            alu_check(7, MIN | 'h201357, i);
        end
        if (W == 32) begin
            alu_check(0, 32'h1234ffff, 32'h43210000);
            alu_check(0, 32'h1234ffff, 32'h43210001);
            alu_op = 0;
            #1;
            if (alu_sum !== 32'h55560000 || alu_data !== 0) $fatal(1, "JALR sum: %h %h", alu_sum, alu_data);
            alu_check(0, 32'h8000ffff, 32'h7fff0001);
        end
        alu_a = MIN | 9;
        alu_b = 3;
        alu_op = (1 << 5) | (1 << 7);
        #1;
        if (alu_data !== {8'h12, {(W-16){1'b0}}, 8'h48}) $fatal(1, "multi-hot shift: %h", alu_data);
        seed = 32'h13579bdf;
        for (n = 0; n < 12; n = n + 1) begin
            ra = $random(seed); rb = $random(seed);
            if (W == 64) begin
                ra = {ra[31:0], $random(seed)};
                rb = {rb[31:0], $random(seed)};
            end
            for (k = 0; k < OPW; k = k + 1)
                alu_check(k, ra, rb);
            for (k = 0; k < 8; k = k + 1)
                bru_case(8'b1 << k, ~ra, rb, ra, rb, ~ra + 4);
        end
        bru_case(8'b0000_0001, 'h1000, 'h24, 'h100, 0, 'h1004);
        bru_case(8'b0000_0001, 'h200, 'h13, 'h20, 0, 'h204);
        bru_case(8'b0000_0001, 'h80, 1, ALL, 0, 'h84);
        bru_case(8'b0000_0001, 'h80, 3, ALL - 1, 0, 'h84);
        bru_case(8'b0000_0001, 'h80, 2, ALL, 0, 'h84);
        bru_case(8'b0000_0010, 'h200, 'h30, 'h100, 0, 'h204);
        bru_case(8'b0000_0010, ALL - 3, 'h10, 'h20, 0, 'h204);
        for (k = 2; k < 8; k = k + 1) begin
            bop = 8'b1 << k;
            bru_case(bop, 'h80, 'h20, 0, 0, 'h84);
            bru_case(bop, 'h80, 'h20, 0, 1, 'h84);
            bru_case(bop, 'h80, 'h20, MIN, ALL >> 1, 'h84);
            bru_case(bop, 'h80, 'h20, ALL, 1, 'h84);
            bru_case(bop, 'h80, 'h20, 1, ALL, 'h84);
            bru_case(bop, 'h80, 'h20, ALL - 1, ALL, 'h84);
        end
        $display("INT_ARITH PASS");
        $finish;
    end
endmodule
