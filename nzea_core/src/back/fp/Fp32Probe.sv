module Fp32Probe #(
    parameter PIPELINE = 0
) (
    input clock, resetN, kill,
    input request,
    output ready,
    input [3:0] request_op,
    input [2:0] request_rm,
    input [31:0] request_a, request_b, request_c,
    output valid,
    input take,
    output reg [31:0] result,
    output reg [4:0] flags
);
    localparam ADD = 4, SUB = 5, MUL = 6, DIV = 7, SQRT = 8,
               EQ = 9, LT = 10, LE = 11, W = 12, WU = 13, FROM_W = 14, FROM_WU = 15;
    localparam IDLE = 0, RECODE = 1, EXEC = 2, MAC = 3, POST = 4,
               DIVIDE = 5, ROUND = 6, PACK = 7, HOLD = 8, PREMUL = 9;
    localparam TININESS_AFTER = 1'b1;
    reg [3:0] state, op;
    reg [2:0] rm;
    reg [31:0] a, b, c;
    wire [32:0] recA, recB, recC, one;
    fNToRecFN #(8, 24) encodeA(a, recA);
    fNToRecFN #(8, 24) encodeB(b, recB);
    fNToRecFN #(8, 24) encodeC(c, recC);
    fNToRecFN #(8, 24) encodeOne(32'h3f800000, one);
    reg [32:0] ra, rb, rc;
    wire add = op == ADD || op == SUB;
    wire [1:0] signOp = op < ADD ? op[1:0] : {1'b0, op == SUB};
    // Multiplication must preserve the product's zero sign even under directed rounding.
    wire [32:0] addend = add ? recB : op == MUL ? {a[31] ^ b[31], 32'b0} : recC;

    wire [23:0] ma, mb;
    wire [47:0] mc;
    wire [5:0] compact;
    wire signed [9:0] exponent;
    wire [4:0] distance;
    wire [25:0] upper;
    mulAddRecFNToRaw_preMul #(8, 24) pre(TININESS_AFTER, signOp, ra, rb, rc, rm,
        ma, mb, mc, compact, exponent, distance, upper);
    reg [23:0] savedMa, savedMb;
    reg [35:0] productLow, productHigh;
    reg [47:0] mulC;
    reg [48:0] sum;
    reg [5:0] savedCompact;
    reg signed [9:0] savedExponent;
    reg [4:0] savedDistance;
    reg [25:0] savedUpper;
    wire fInvalid, fNan, fInf, fZero, fSign;
    wire signed [9:0] fExp;
    wire [26:0] fSig;
    mulAddRecFNToRaw_postMul #(8, 24) post(savedCompact, savedExponent, savedDistance,
        savedUpper, sum, rm, fInvalid, fNan, fInf, fZero, fSign, fExp, fSig);

    wire divReady, divValid, dInvalid, dInfinite, dNan, dInf, dZero, dSign;
    wire signed [9:0] dExp;
    wire [26:0] dSig;
    wire startDiv = state == EXEC && (op == DIV || op == SQRT) && !kill;
    divSqrtRecFNToRaw_small #(8, 24) divsqrt(resetN, clock, TININESS_AFTER, divReady, startDiv,
        op == SQRT, ra, rb, rm, divValid, , , dInvalid, dInfinite, dNan, dInf, dZero, dSign, dExp, dSig);

    reg invalid, infinite, nan, inf, zero, sign;
    reg signed [9:0] exp;
    reg [26:0] sig;
    wire [32:0] rounded;
    wire [4:0] roundFlags;
    roundRawFNToRecFN #(8, 24, 0) roundResult(TININESS_AFTER, invalid, infinite, nan, inf,
        zero, sign, exp, sig, rm, rounded, roundFlags);
    reg [32:0] encoded;
    wire [31:0] ieee;
    recFNToFN #(8, 24) decode(encoded, ieee);

    wire lt, eq;
    wire [4:0] compareFlags;
    compareRecFN #(8, 24) compare(ra, rb, op != EQ, lt, eq, , , compareFlags);
    wire predicate = op == EQ ? eq : op == LT ? lt : lt || eq;
    wire [31:0] integerResult;
    wire [2:0] intFlags;
    recFNToIN #(8, 24, 32) toInt(TININESS_AFTER, ra, rm, op == W, integerResult, intFlags);
    wire [32:0] converted;
    wire [4:0] convertFlags;
    wire rawZero, rawSign;
    wire signed [7:0] rawExp;
    wire [32:0] rawSig;
    reg intZero, intSign;
    reg signed [7:0] intExp;
    reg [32:0] intSig;
    iNToRawFN #(32) fromInt(op == FROM_W, a, rawZero, rawSign, rawExp, rawSig);
    // HardFloat Release 1 iNToRecFN uses clog2(32)+1 exponent bits and options 1 | 4.
    roundAnyRawFNToRecFN #(6, 32, 8, 24, 1 | 4) roundInt(TININESS_AFTER,
        1'b0, 1'b0, 1'b0, 1'b0, intZero, intSign, intExp, intSig, rm, converted, convertFlags);

    // A canceled divide runs to completion internally. Never attribute its response to the next request.
    assign ready = resetN && !kill && state == IDLE && divReady;
    assign valid = state == HOLD && !kill;
    always @(posedge clock) begin
        if (!resetN || kill) state <= IDLE;
        else case (state)
            IDLE: if (ready && request) begin
                {op, rm, a, b, c} <= {request_op, request_rm, request_a, request_b, request_c};
                state <= RECODE;
            end
            RECODE: begin
                {intZero, intSign, intExp, intSig} <= {rawZero, rawSign, rawExp, rawSig};
                ra <= recA;
                rb <= add ? one : recB;
                rc <= addend;
                state <= EXEC;
            end
            EXEC: case (op)
                DIV, SQRT: state <= DIVIDE;
                EQ, LT, LE: begin
                    {result, flags} <= {31'b0, predicate, compareFlags};
                    state <= HOLD;
                end
                W, WU: begin
                    {result, flags} <= {integerResult, |intFlags[2:1], 3'b0, intFlags[0]};
                    state <= HOLD;
                end
                FROM_W, FROM_WU: begin
                    {encoded, flags} <= {converted, convertFlags};
                    state <= PACK;
                end
                default: begin
                    if (PIPELINE != 0) begin
                        savedMa <= ma;
                        savedMb <= mb;
                        mulC <= mc;
                        {savedCompact, savedExponent, savedDistance, savedUpper} <= {compact, exponent, distance, upper};
                        state <= PREMUL;
                    end else begin
                        productLow <= ma * mb[11:0];
                        productHigh <= ma * mb[23:12];
                        mulC <= mc;
                        {savedCompact, savedExponent, savedDistance, savedUpper} <= {compact, exponent, distance, upper};
                        state <= MAC;
                    end
                end
            endcase
            PREMUL: begin
                productLow <= savedMa * savedMb[11:0];
                productHigh <= savedMa * savedMb[23:12];
                state <= MAC;
            end
            MAC: begin
                sum <= {13'b0, productLow} + {1'b0, productHigh, 12'b0} + {1'b0, mulC};
                state <= POST;
            end
            POST: begin
                {invalid, infinite, nan, inf, zero, sign, exp, sig} <= {fInvalid, 1'b0, fNan, fInf, fZero, fSign, fExp, fSig};
                state <= ROUND;
            end
            DIVIDE: if (divValid) begin
                {invalid, infinite, nan, inf, zero, sign, exp, sig} <= {dInvalid, dInfinite, dNan, dInf, dZero, dSign, dExp, dSig};
                state <= ROUND;
            end
            ROUND: begin
                {encoded, flags} <= {rounded, roundFlags};
                state <= PACK;
            end
            PACK: begin
                result <= ieee;
                state <= HOLD;
            end
            HOLD: if (take) state <= IDLE;
            default: state <= IDLE;
        endcase
    end
endmodule
