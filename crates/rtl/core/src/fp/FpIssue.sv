module FpIssue #(
    parameter PIPELINE = 0
) (
    input clock, resetN, flush, valid, drained, csrBusy, issue, commit, enabled,
    input [4:0] outstanding,
    input [4:0] op,
    input [31:0] inst, rs1, csrSource, wb,
    output ready, illegal, compute, store, csr,
    output reg [31:0] value,
    output [31:0] storeData, oldCsr,
    output dirty, traceValid, traceWrite,
    output [4:0] traceRd,
    output [7:0] traceCsr
);
    reg [31:0] fpr [0:31];
    reg [7:0] fcsr, nextCsr;
    reg pending, writeFpr, changeCsr;
    reg [4:0] rd, fpCountdown;
    wire [31:0] a = fpr[inst[19:15]], b = fpr[inst[24:20]], c = fpr[inst[31:27]];
    wire [2:0] funct3 = inst[14:12];
    wire [2:0] rm = funct3 == 7 ? fcsr[7:5] : funct3;
    wire [1:0] addr = inst[21:20];
    assign csr = inst[6:0] == 7'h73 && inst[31:22] == 0 && addr != 0 && funct3[1:0] != 0;
    assign compute = op < 24;
    assign store = op == 25;
    wire fp = op != 31 || csr;
    wire arithmetic = op < 16;
    wire rounded = op <= 8 || (op >= 12 && op <= 15);
    wire invalid = !enabled || (rounded && rm > 4);
    wire readsGprUnchecked = op == 14 || op == 15 || op == 23;
    wire needsDrain = (PIPELINE == 0) ? 1'b1 : (csr || invalid || readsGprUnchecked || csrBusy);
    wire gateOk = needsDrain ? drained : 1'b1;
    wire selectFp = valid && fp && gateOk && !pending;
    assign illegal = selectFp && invalid;
    wire done;
    wire [31:0] result;
    wire [4:0] flags;
    Fp32Probe #(.PIPELINE(PIPELINE)) unit(.clock(clock), .resetN(resetN), .kill(flush),
        .request(selectFp && arithmetic && !invalid), .ready(), .request_op(op[3:0]), .request_rm(rm),
        .request_a(op == 14 || op == 15 ? rs1 : a), .request_b(b), .request_c(c),
        .valid(done), .take(issue && arithmetic), .result(result), .flags(flags));
    assign ready = (PIPELINE == 0)
        ? (!pending && (!fp || (drained && !invalid && (!arithmetic || done))))
        : (!fp || (!pending && gateOk && !invalid && (!arithmetic || done)));
    assign storeData = b;
    assign oldCsr = addr == 1 ? {27'b0, fcsr[4:0]} : addr == 2 ? {29'b0, fcsr[7:5]} : {24'b0, fcsr};
    wire [7:0] updated = funct3[1:0] == 1 ? csrSource[7:0] :
                         funct3[1:0] == 2 ? oldCsr[7:0] | csrSource[7:0] : oldCsr[7:0] & ~csrSource[7:0];
    wire [7:0] merged = addr == 1 ? {fcsr[7:5], updated[4:0]} : addr == 2 ? {updated[2:0], fcsr[4:0]} : updated;
    wire expZero = a[30:23] == 0, expFull = &a[30:23], fracZero = a[22:0] == 0;
    wire nanA = expFull && !fracZero, nanB = (&b[30:23]) && |b[22:0];
    wire snan = (nanA && !a[22]) || (nanB && !b[22]);
    wire less = a[31] != b[31] ? a[31] : a[31] ? a[30:0] > b[30:0] : a[30:0] < b[30:0];
    wire [3:0] category = nanA ? (a[22] ? 9 : 8) : expFull ? (a[31] ? 0 : 7) :
                          !expZero ? (a[31] ? 1 : 6) : !fracZero ? (a[31] ? 2 : 5) : (a[31] ? 3 : 4);
    always @* begin
        case (op)
            16: value = {b[31], a[30:0]};
            17: value = {~b[31], a[30:0]};
            18: value = {a[31] ^ b[31], a[30:0]};
            19, 20: value = nanA && nanB ? 32'h7fc00000 : nanA ? b : nanB ? a : (less ^ (op == 20)) ? a : b;
            21: value = a;
            22: value = 32'b1 << category;
            23: value = rs1;
            default: value = result;
        endcase
    end
    wire [4:0] accrued = arithmetic ? flags : {((op == 19 || op == 20) && snan), 4'b0};
    assign traceValid = (PIPELINE == 0) ? (commit && pending) : (commit && pending && fpCountdown == 5'd1);
    assign traceWrite = traceValid && writeFpr;
    assign traceRd = rd;
    assign traceCsr = nextCsr;
    assign dirty = traceValid && (writeFpr || changeCsr);
    always @(posedge clock) begin
        if (!resetN) begin
            pending <= 0;
            fcsr <= 0;
            fpCountdown <= 0;
        end else begin
            if (traceValid) begin
                if (writeFpr) fpr[rd] <= wb;
                fcsr <= nextCsr;
            end
            if (flush || traceValid) begin
                pending <= 0;
                fpCountdown <= 0;
            end else if (pending && commit) begin
                fpCountdown <= fpCountdown - 5'd1;
            end else if (issue && fp) begin
                pending <= 1;
                fpCountdown <= outstanding + (commit ? 5'd0 : 5'd1);
                rd <= inst[11:7];
                writeFpr <= op <= 8 || (op >= 14 && op <= 20) || op == 23 || op == 24;
                changeCsr <= csr ? (funct3[1:0] == 1 || inst[19:15] != 0) : |accrued;
                nextCsr <= csr ? merged : fcsr | {3'b0, accrued};
            end
        end
    end
endmodule
