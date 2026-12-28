module imm_decode #(parameter XLEN = 32) (
    input [31:0] payload,
    input [2:0] format,
    output mismatch
);
    reg [31:0] inst;
    reg [XLEN-1:0] expected;
    wire [XLEN-1:0] imm;
    Idu idu(.in_bits_inst(inst), .out_bits_imm(imm));

    always @* begin
        case (format)
            0: begin
                inst = {payload[31:15], 3'b000, payload[11:7], 7'b0010011};
                expected = $signed(payload[31:20]);
            end
            1: begin
                inst = {payload[31:15], 3'b010, payload[11:7], 7'b0100011};
                expected = $signed({payload[31:25], payload[11:7]});
            end
            2: begin
                inst = {payload[31:15], 3'b000, payload[11:7], 7'b1100011};
                expected = $signed({payload[31], payload[7], payload[30:25], payload[11:8], 1'b0});
            end
            3: begin
                inst = {payload[31:7], 7'b0110111};
                expected = $signed({payload[31:12], 12'b0});
            end
            4: begin
                inst = {payload[31:7], 7'b1101111};
                expected = $signed({payload[31], payload[19:12], payload[20], payload[30:21], 1'b0});
            end
            5: begin
                inst = {payload[31:15], 3'b101, payload[11:7], 7'b1110011};
                expected = payload[19:15];
            end
            default: begin
                inst = {payload[31:7], 7'b0000000};
                expected = $signed(payload[31:20]);
            end
        endcase
    end
    assign mismatch = imm != expected;
endmodule
