#import "../lab-report.typ": lab-report, lab-table, dbox, darrow, wave

#show: lab-report.with(
  lab-num: 1,
  lab-name: "处理器核设计",
  hours: 24,
)

= 一、逻辑电路结构与仿真波形

本实验分两个阶段完成处理器核的基础部件与整机：实验项目 1 实现课程接口的 32×32 位寄存器堆和 32 位算术逻辑单元，实验项目 2 用这些部件实现一个 32 位单周期 RISC-V 处理器。寄存器堆由时序的寄存器组与组合的读选择网络组成，写口在时钟上升沿更新；ALU 是纯组合逻辑，结果和标志位都在同一个组合路径上产生。单周期处理器在一个时钟周期内完成取指、译码、读寄存器、执行、访存和写回，PC 是唯一的体系结构状态；整机覆盖 RV32I 的整数运算、移位、加载/存储、分支、JAL/JALR、LUI 和 AUIPC，不包含 CSR、中断和系统指令。各模块都用课程 testbench 的行为级参考模型逐拍比对，另外用自测覆盖参考模型未覆盖的操作。

== （一）寄存器堆设计

#lab-table(
  columns: (1.1fr, 0.7fr, 0.7fr, 2.6fr),
  table.header([信号], [方向], [位宽], [说明]),
  [`clk`], [输入], [1], [时钟，上升沿写入],
  [`waddr`], [输入], [5], [写地址],
  [`raddr1` / `raddr2`], [输入], [5], [两个读地址],
  [`wen`], [输入], [1], [写使能],
  [`wdata`], [输入], [32], [写数据],
  [`rdata1` / `rdata2`], [输出], [32], [两个读口的数据],
)

寄存器堆包含 32 个 32 位寄存器。0 号寄存器不占用存储单元，读 0 号时直接返回 0，写 0 号时写使能被屏蔽；其余 31 个寄存器按 `waddr - 1` 存放。读口是异步的：`raddr1/raddr2` 变化后，读数据经过一个 32 选 1 的选择网络立即变化，不等待时钟。写口是同步的：只有 `wen = 1` 且 `waddr != 0` 时，`wdata` 才在 `clk` 的上升沿写入对应寄存器。

同一个周期内读写同一个寄存器是允许的。读口在时钟沿之前看到的是旧值，写口在时钟沿把新值写入；因此 `add r1, r1, r1` 这样的指令读到的是本条指令执行前的 `r1`，结果在下一个时钟沿写回。这个行为由“异步读 + 同步写”的接口自然保证，不需要额外的旁路。

#figure(
  block(width: 100%, inset: 5pt, stroke: 0.5pt + luma(180), radius: 2pt)[
    #grid(
      columns: (1fr, auto, 1.25fr, auto, 1fr),
      gutter: 3mm,
      align: horizon,
      dbox([读地址\\ `raddr1/2`]),
      darrow(),
      dbox([32 选 1 读选择\\ 地址 0 强制输出 0]),
      darrow(),
      dbox([读数据\\ `rdata1/2`]),
    )
    #v(3mm)
    #grid(
      columns: (1fr, auto, 1.25fr, auto, 1fr),
      gutter: 3mm,
      align: horizon,
      dbox([写地址 / 写数据\\ `waddr/wdata/wen`]),
      darrow(),
      dbox([写译码\\ 32×32 位寄存器组\\ x1..x31，x0 不存]),
      darrow(),
      dbox([上升沿写入\\ `waddr = 0` 被屏蔽]),
    )
  ],
  caption: [寄存器堆的读、写通路],
) <fig-reg-file>

关键的写使能与写译码如下。`|waddr` 表示地址非零，只有它和 `wen` 同时为 1 时才允许写入；读口用 `casez` 把 0 号地址单独映射到常数 0。

```verilog
wire _GEN_1 = wen & (|waddr);
always @(posedge clk) begin
  if (_GEN_1 & waddr == 5'h1)  xregs_0  <= wdata;
  if (_GEN_1 & waddr == 5'h2)  xregs_1  <= wdata;
  // ...
  if ((&waddr))                xregs_30 <= wdata;
end

assign rdata1 = casez_tmp;    // raddr1=0 -> 0, 1 -> xregs_0, ...
assign rdata2 = casez_tmp_0;
```

#wave(
  "waves/reg_file/dump.vcd",
  "reg_file_test",
  ("clk", "wen", "waddr"),
  at: "0-16",
  px: 20,
  caption: [寄存器堆写入：`wen = 1` 时 `waddr` 从 0 开始递增；写 0 号寄存器的操作被忽略，后续写入从 1 号开始。],
) <fig-reg-write>

读口的异步行为用同一组读写 stimuli 验证。下表是 `reg_file_input.vh` 中前四个写入及其随后读回的值；写入 `x0` 的操作被忽略，读回仍为 0。

#lab-table(
  columns: (0.8fr, 1.2fr, 1.2fr),
  table.header([寄存器], [写入值], [随后读回]),
  [`x1`], [`0x12153524`], [`0x12153524`],
  [`x2`], [`0x1158a1b8`], [`0x1158a1b8`],
  [`x3`], [`0x78fdc89a`], [`0x78fdc89a`],
  [`x10`], [`0xec789fbb`], [`0xec789fbb`],
  [`x0`], [`0xdeadbeef`], [`0x00000000`],
)
#align(center)[#text(size: 9pt)[表 1：寄存器堆的写入与读回]]

验证分两部分。课程 testbench 先把 0..31 号寄存器逐个写入，再按 `reg_file_input.vh` 做读写组合，并把两个读口与 `reg_file_reference.v` 逐拍比较；运行输出 `Success: finished reg_file testbench.`，结束于 4,059 ns。自测另外做了 2,000 组随机读地址，先写满 32 个寄存器，再随机读两个地址并与影子数组比较，覆盖 `x0` 写入、读写同址和随机地址组合，输出 `REG_FILE: PASS`。

== （二）算术逻辑单元设计

#lab-table(
  columns: (0.9fr, 0.7fr, 0.7fr, 2.6fr),
  table.header([信号], [方向], [位宽], [说明]),
  [`A` / `B`], [输入], [32], [两个操作数],
  [`ALUop`], [输入], [3], [操作码],
  [`Result`], [输出], [32], [运算结果],
  [`Zero`], [输出], [1], [结果为 0],
  [`CarryOut`], [输出], [1], [无符号进位 / 借位],
  [`Overflow`], [输出], [1], [有符号溢出],
)

ALU 支持讲义表格中的 8 种操作。必做操作是 AND、OR、ADD、SUB、SLT；实现还提供了 SLTU、XOR、NOR，操作码顺序与课程接口一致。

#lab-table(
  columns: (0.8fr, 2.4fr, 1.2fr, 1.5fr),
  table.header([ALUop], [操作], [核心电路], [标志位]),
  [`000`], [按位与], [与门], [Zero],
  [`001`], [按位或], [或门], [Zero],
  [`010`], [加法], [前缀加法器 A+B], [Zero, CarryOut, Overflow],
  [`011`], [无符号小于], [前缀比较器], [Zero],
  [`100`], [按位异或], [异或门], [Zero],
  [`101`], [按位或非], [或非门], [Zero],
  [`110`], [减法], [前缀加法器 A+~B+1], [Zero, CarryOut, Overflow],
  [`111`], [有符号小于], [符号位 + 无符号比较], [Zero],
)

实现上没有使用 `-`、`<`、`>` 运算符。加法和减法共用“前缀加法器 + 进位”的结构：加法把 `B` 和 `cin = 0` 送入，减法把 `~B` 和 `cin = 1` 送入；无符号小于用前缀比较器得到 `A < B`；有符号小于在符号位不同时直接取 `A[31]`，符号位相同时复用无符号比较结果。结果再由 `ALUop` 选择，标志位只在加、减时有效。

```verilog
wire [31:0] result_0 =
  ALUop[2]
    ? (ALUop[1]
         ? (ALUop[0] ? {31'h0, signsDiffer ? A[31] : _unsignedLess_lt} : _$4_sum)
         : ALUop[0] ? ~result : A ^ B)
    : ALUop[1]
        ? (ALUop[0] ? {31'h0, _unsignedLess_lt} : _$2_sum)
        : ALUop[0] ? result : A & B;

assign Overflow = isAdd & ~signsDiffer & addOverflow
                | isSub &  signsDiffer & addOverflow;
assign CarryOut = isAdd & _$2_cout | isSub & ~_$4_cout;
assign Zero     = result_0 == 32'h0;
```

`CarryOut` 的口径与课程参考模型一致：加法取进位输出，减法取借位（`~cout`），其余操作输出 0。`Overflow` 只在有符号加、减时有效：加法要求两个操作数同号且结果异号，减法要求两个操作数异号且结果与原操作数异号。其余操作把这两个标志置 0，避免未定义值继续向总线传播。

#figure(
  block(width: 100%, inset: 5pt, stroke: 0.5pt + luma(180), radius: 2pt)[
    #grid(
      columns: (1fr, auto, 1.4fr, auto, 1fr),
      gutter: 3mm,
      align: horizon,
      dbox([A / B\ 32 位]),
      darrow(),
      dbox([两个前缀加法器\ 一个前缀比较器\ 与 / 或 / 异或 / 或非]),
      darrow(),
      dbox([按 `ALUop` 选择\ `Result`]),
    )
  ],
  caption: [ALU 的运算通路；`Zero` 来自 `Result == 0`，`CarryOut` 来自加法进位或减法借位，`Overflow` 来自符号位判断],
) <fig-alu>

#wave(
  "waves/alu/dump.vcd",
  "alu_test",
  ("ALUop", "A", "B", "Result", "CarryOut", "Overflow"),
  at: "5330-5410",
  px: 6,
  caption: [ADD 组：`0xffffffff + 0xffffffff = 0xfffffffe`，`CarryOut = 1`；`0x80000000 + 0xffffffff = 0x7fffffff`，两个操作数同为负数、结果为正，`Overflow = 1`。],
) <fig-alu-add>

#wave(
  "waves/alu/dump.vcd",
  "alu_test",
  ("ALUop", "A", "B", "Result", "CarryOut", "Overflow"),
  at: "10660-10740",
  px: 6,
  caption: [SLT 组：`0xffffffff < 0xffffffff` 为假，`0xfffffffe < 0xffffffff` 为真（-2 < -1），`0x80000001 < 0xffffffff` 为真（最小负数 < -1）。],
) <fig-alu-slt>

课程 ALU testbench 覆盖 AND、OR、ADD、SUB、SLT 的边界组合，并在每个上升沿把 `Result`、`Zero` 以及 ADD/SUB 的 `CarryOut`、`Overflow` 与 `alu_reference.v` 比较；运行输出 `Success: finished alu testbench.`，结束于 13,310 ns。自测对 8 种操作各跑 5,000 组随机向量，共 40,000 组，按讲义规格检查结果和四个标志位，输出 `ALU: PASS`。课程的参考模型只覆盖必做操作，因此 `011`（SLTU）等扩展操作由自测按讲义表格单独检查。

== （三）其他关键模块

ALU 的两个核心子模块是 32 位前缀加法器和 32 位前缀比较器。它们都把 32 位进位链拆成 1、2、4、8、16 位的并行前缀级：每一级把相邻的“产生 / 传播”合并，最后用 `a ^ b ^ carry` 得到和。这样进位链的长度随 `log2(32) = 5` 增长，而不是随 32 位线性增长。生成的前缀中间信号加了 `(* keep *)`，避免综合工具把它们全部折叠掉，便于在综合报告和波形里对应到源码。

```verilog
wire [31:0] _$2   = a | b;
wire [31:0] _$2_0 = ~(a & b | _$2 & {31'h0, cin});
(* keep *) wire [31:0] _$2_2  = ~(_$2_0 & (_$2_1 | {_$2_0[30:0], 1'h1}));
(* keep *) wire [31:0] _$2_4  = ~(_$2_3 & {_$2_2[29:0], 2'h0} | _$2_2);
(* keep *) wire [31:0] _$2_6  = ~(_$2_4 & (_$2_5 | {_$2_4[27:0], 4'hF}));
(* keep *) wire [31:0] _$2_8  = ~(_$2_7 & {_$2_6[23:0], 8'h0} | _$2_6);
(* keep *) wire [31:0] _$2_10 = ~(_$2_8 & (_$2_9 | {_$2_8[15:0], 16'hFFFF}));
assign sum  = a ^ b ^ {_$2_10[30:0], cin};
assign cout = _$2_10[31];
```

== （四）单周期处理器总体结构

#lab-table(
  columns: (1.2fr, 0.7fr, 0.7fr, 2.8fr),
  table.header([信号], [方向], [位宽], [说明]),
  [`clk`], [输入], [1], [时钟],
  [`rst`], [输入], [1], [复位，PC 清零],
  [`PC`], [输出], [32], [当前指令地址],
  [`Instruction`], [输入], [32], [当前指令],
  [`Address`], [输出], [32], [数据存储器地址],
  [`MemRead` / `MemWrite`], [输出], [1], [读 / 写使能],
  [`Write_data`], [输出], [32], [写数据],
  [`Write_strb`], [输出], [4], [字节写掩码],
  [`Read_data`], [输入], [32], [读数据],
)

#figure(
  block(width: 100%, inset: 5pt, stroke: 0.5pt + luma(180), radius: 2pt)[
    #grid(
      columns: (1fr, auto, 1fr, auto, 1fr, auto, 1fr),
      gutter: 2mm,
      align: horizon,
      dbox([`PC`]),
      darrow(),
      dbox([指令存储器\\ 异步读]),
      darrow(),
      dbox([译码 / 控制]),
      darrow(),
      dbox([寄存器堆\\ 2R1W]),
    )
    #v(2mm)
    #grid(
      columns: (1fr, auto, 1fr, auto, 1fr, auto, 1fr),
      gutter: 2mm,
      align: horizon,
      dbox([ALU\\ 地址 / 运算]),
      darrow(),
      dbox([Shifter\\ 逻辑 / 算术移位]),
      darrow(),
      dbox([数据存储器\\ `MemRead/MemWrite`]),
      darrow(),
      dbox([写回选择\\ ALU / load / pc+4 / immU]),
    )
  ],
  caption: [单周期处理器的数据通路],
) <fig-cpu-datapath>

单周期结构的核心约束是：一条指令的所有组合操作必须在一个时钟周期内完成。PC 在上升沿更新，指令存储器、寄存器堆读口、ALU、数据存储器和写回选择都在同一拍内组合地产生结果，寄存器堆写口在下一个上升沿接收结果。因此不存在流水线寄存器，也不存在跨指令的旁路；每条指令的延迟就是整条组合路径的延迟。

控制单元由 opcode、funct3 和 funct7 译码出 `regWrite`、`aluASel`、`aluBSel`、`aluOp`、`shiftSel`、`shiftOp`、`wbSel`、`MemRead`、`MemWrite` 和 `nextPc`。ALU 同时承担地址计算和跳转目标计算：load/store 把 `rs1 + imm` 放到 `Address`，JAL/JALR 把目标地址放到 `Address`，AUIPC 把 `pc + imm` 放到结果；分支比较仍由 ALU 完成，分支目标用单独的加法器计算 `pc + immB`。

#lab-table(
  columns: (1.1fr, 0.9fr, 1.4fr, 1.4fr, 1.2fr),
  table.header([指令类], [opcode], [ALU A / B], [写回], [访存]),
  [R 型], [`0110011`], [`rs1` / `rs2`], [ALU 结果], [无],
  [I 型算术], [`0010011`], [`rs1` / `immI`], [ALU 或 shifter], [无],
  [Load], [`0000011`], [`rs1` / `immI`], [load 数据], [`MemRead`],
  [Store], [`0100011`], [`rs1` / `immS`], [无], [`MemWrite`],
  [Branch], [`1100011`], [`rs1` / `rs2`], [无], [无],
  [JAL], [`1101111`], [`PC` / `immJ`], [`pc + 4`], [无],
  [JALR], [`1100111`], [`rs1` / `immI`], [`pc + 4`], [无],
  [LUI], [`0110111`], [`0` / `immU`], [`immU`], [无],
  [AUIPC], [`0010111`], [`PC` / `immU`], [`pc + immU`], [无],
)

== （五）立即数与译码

RISC-V 的立即数分散在指令的不同位段。实现按 I/S/B/U/J 五种格式拼接，再做符号扩展；U 型只取高 20 位并左移 12 位，J 型和 B 型的最低位置 0。下表是各格式的拼接方式。

#lab-table(
  columns: (0.6fr, 2.8fr, 1.2fr),
  table.header([格式], [拼接], [扩展]),
  [I], [`inst[31:20]`], [符号扩展 12 位],
  [S], [`inst[31:25]`、`inst[11:7]`], [符号扩展 12 位],
  [B], [`inst[31]`、`inst[7]`、`inst[30:25]`、`inst[11:8]`、`0`], [符号扩展 13 位],
  [U], [`inst[31:12]`、`12'b0`], [不需要],
  [J], [`inst[31]`、`inst[19:12]`、`inst[20]`、`inst[30:21]`、`0`], [符号扩展 21 位],
)

控制信号的生成可以分成三层。第一层按 opcode 判断指令类；第二层按 funct3/funct7 选择 ALU 操作、移位类型和分支条件；第三层按指令类选择 ALU 的 A/B 输入、写回源和访存使能。这样写的好处是每一层只关心自己的字段，修改一条指令时不需要在整条数据通路上找所有相关信号。

```verilog
wire isR      = opcode == 7'h33;
wire isI      = opcode == 7'h13;
wire isLoad   = opcode == 7'h03;
wire isStore  = opcode == 7'h23;
wire isBranch = opcode == 7'h63;
wire isJal    = opcode == 7'h6F;
wire isJalr   = opcode == 7'h67;
wire isLui    = opcode == 7'h37;
wire isAuipc  = opcode == 7'h17;

wire branchCond = (isBranch & funct3 == 3'h0) ? aluZero :
                  (isBranch & funct3 == 3'h1) ? ~aluZero :
                  (isBranch & funct3 == 3'h4) ? aluLess :
                  (isBranch & funct3 == 3'h5) ? ~aluLess :
                  (isBranch & funct3 == 3'h6) ? aluLess :
                  (isBranch & funct3 == 3'h7) ? ~aluLess : 1'b0;
```

== （六）访存与写回

Load/store 的地址都是 `rs1 + imm`，区别在写数据、写掩码和读数据的处理。`Read_data` 是按字对齐的 32 位数据，处理器先按 `Address[1:0]` 右移 `8 × offset` 位，再按 `funct3` 做符号或零扩展，得到 LB/LH/LBU/LHU 的结果。Store 把 `rs2` 左移同样的位数，并按 `funct3` 生成 1 字节、2 字节或 4 字节的 `Write_strb`；`Write_strb` 再左移 `offset`，保证字节通道对齐。

```verilog
wire [1:0]  byteOffset = Address[1:0];
wire [31:0] shifted    = Read_data >> (byteOffset << 3);
wire [31:0] loadByte   = {{24{shifted[7]}},  shifted[7:0]};
wire [31:0] loadHalf   = {{16{shifted[15]}}, shifted[15:0]};
wire [31:0] loadByteU  = {24'h0, shifted[7:0]};
wire [31:0] loadHalfU  = {16'h0, shifted[15:0]};

wire [6:0]  writeStrb  = {3'h0, strbBase} << byteOffset;
wire [31:0] writeData  = storeShifted;  // rs2 << (byteOffset << 3)
```

写回源由 `wbSel` 选择：ALU 结果、load 数据、`pc + 4`（JAL/JALR）或 `immU`（LUI）；SLL/SRL/SRA 的结果来自独立的 shifter，优先级高于 `wbSel`。JALR 的目标地址是 `(rs1 + immI) & ~1`，最低位清零；JAL 的目标是 `pc + immJ`；分支的目标是 `pc + immB`。`nextPc` 在这三者与 `pc + 4` 之间选择。

```verilog
wire [31:0] nextPc = isBranch & branchCond ? branchTarget :
                     (isJal | isJalr)       ? jumpTarget   : pcPlus4;
always @(posedge clk) begin
  if (rst) pc <= 32'h0;
  else     pc <= nextPc;
end

assign PC        = pc;
assign Address   = aluResult;
assign MemWrite  = isStore;
assign Write_data = writeData;
assign Write_strb = writeStrb;
assign MemRead   = isLoad;
```

#wave(
  "waves/simple_cpu/dump.fst",
  "simple_cpu_test.u_simple_cpu",
  ("PC", "Instruction", "MemWrite", "cpu_mem_addr", "cpu_mem_wstrb", "cpu_mem_wdata"),
  at: "110-200",
  px: 6,
  caption: [连续 store：`PC` 从 `0x50` 递增到 `0x60`，`MemWrite` 在每条 store 指令的周期为 1，`Address` 按字节偏移落在 `0x3ff8`–`0x3ffc`；`Write_strb` 从单字节掩码变为 `0xf`，最后一笔写数据 `0x14`。],
) <fig-cpu-store>

#wave(
  "waves/simple_cpu/dump.fst",
  "simple_cpu_test.u_simple_cpu",
  ("PC", "Instruction", "MemRead", "cpu_mem_addr", "Rdata"),
  at: "4300-4400",
  px: 6,
  caption: [Load：`MemRead` 为 1 时 `Address` 给出数据地址，`Read_data` 在同一周期返回，随后经写回选择进入寄存器堆。],
) <fig-cpu-load>

== （七）单周期处理器的验证

课程 testbench 用 `wanshu.mem` 作为指令/数据镜像，检测到结束写入（`MemWrite = 1`、`Address = 0x0c`、`Write_data = 0`）后输出 `Benchmark simulation passed!!!`，并在 115,670 ns 调用 `$finish`。仿真过程中 `$readmemh` 提示镜像字数少于 testbench 的 1024 字数组，这是 testbench 的填充方式，不影响处理器执行。

自测用一个 5 条指令的程序检查数据通路：

```asm
addi x1, x0, 5      # x1 = 5
addi x2, x0, 7      # x2 = 7
add  x3, x1, x2     # x3 = 12
sw   x3, 0(x0)      # dmem[0] = 12
jal  x0, 0          # 停在原地
```

testbench 在第 30 ns 检查 `dmem[3] = 12`（按字地址 3 访问 `0x0c`），输出 `CPU: PASS`。这个程序同时覆盖了 I 型、R 型、store 和 JAL；完整的 37 条指令路径由课程 `wanshu` 基准覆盖。

= 二、实验过程中遇到的问题、思考过程及解决方法

== （一）0 号寄存器的读写

一种容易出现的写法是只屏蔽读口：读 0 号时输出 0，但写口仍允许写 0 号。这样写 0 号会真实写入存储单元，只是读口把它遮住；一旦读口的选择逻辑改动，隐藏的写入就会暴露。最终把 0 号从存储数组中完全移除：数组只存 x1..x31，读 0 号走常数 0，写使能加上 `|waddr` 条件。课程 testbench 专门写了一次 0 号寄存器并检查它仍为 0，自测也重复了这个检查。

== （二）同一周期读写同一寄存器

`add r1, r1, r1` 要求读到旧值、写回新值。寄存器堆的读是异步的，写是上升沿触发的，所以读口在沿前看到旧值，写口在沿上更新；两者不会互相覆盖。这一点不需要额外的旁路，但要求读选择网络和写寄存器组分开描述，不能把读逻辑写成“先写后读”的顺序块。

== （三）未定义标志的处理

讲义说 `CarryOut`、`Overflow` 在非加减操作时“未定义”。如果让它们保持 X，仿真里会看到 X，综合后又会变成某个确定值，前后不一致。实现选择在非 ADD/SUB 时把两个标志置 0，并在 testbench 里只在 ADD/SUB 时比较它们；这样既符合“未定义”的语义，也避免 X 传播到后续逻辑。

== （四）有符号比较

SLT 不能直接用无符号比较器。两个操作数符号不同，负数一定小于正数；符号相同时，无符号比较的结果与有符号比较一致。实现用 `signsDiffer ? A[31] : unsignedLess` 得到有符号比较结果，再用 31 个 0 拼接成 32 位结果。这个写法也让 SLT 和 SLTU 复用同一个前缀比较器。

== （五）前缀加法器的调试

并行前缀加法器的中间信号很多，综合后名称会被改写。为了在综合报告里定位进位链，前缀级的中间 wire 加了 `(* keep *)`；调试时可以把这些 wire 对应回源码中的级数。另一个问题是 Verilog 的 `+` 会推断出加法器，但减法不能写 `-`；减法统一写成 `A + ~B + 1`，并把 `cin` 作为加法器输入，保证加、减共用同一套电路。

== （六）指令存储器是异步读的

课程 testbench 用 `assign Instruction = imem[PC[11:2]]` 把指令存储器做成组合读，因此处理器不能在取指阶段等待时钟沿。实现把 PC 作为唯一的时序状态，指令译码、寄存器读、ALU、访存和写回全部放在同一拍；如果按多周期思路加一个“取指完成”状态，反而会破坏单周期的 trace 对齐。

== （七）黑盒模块与文件列表

`alu`、`reg_file`、`shifter` 是实验项目 1 的独立模块，处理器的 dump 只声明它们，不把模块体内联进来；文件列表里仍然保留各自的源文件。课程 testbench 还按名字检查 `RF_wen`、`RF_waddr`、`RF_wdata`，所以生成 RTL 时必须保留这些中间信号的名字。最初把寄存器堆直接内联后，testbench 看不到这三个信号，trace 对不上；改成黑盒实例并保留名字后恢复。

== （八）寄存器堆没有复位

寄存器堆接口没有复位，x0 由寄存器堆内部硬连线为 0；处理器只在 `rst` 时把 PC 清 0，不复位寄存器堆。因此程序必须自己初始化要用的寄存器，不能依赖寄存器堆的初值。课程基准在启动代码里完成初始化；自测程序也只读自己写过的寄存器。

== （九）字节/半字访存

Load/store 最容易出错的是地址偏移和数据对齐。`Read_data` 是字对齐的，LB/LH 需要先右移 `8 × Address[1:0]` 位，再做符号扩展；LBU/LHU 做零扩展。Store 需要把 `rs2` 左移同样的位数，并把 `Write_strb` 左移 `Address[1:0]`，否则字节写会落到错误的通道。波形中连续 store 的 `Write_strb` 从单字节掩码变成 `0xf`，就是这一逻辑的体现。

== （十）分支与跳转目标

分支指令用 ALU 的 `Zero` 和结果最低位判断相等/小于，分支目标用单独的加法器计算 `pc + immB`，因为 ALU 正在做比较，不能在同一拍再算一次地址。JALR 的目标是 `(rs1 + immI) & ~1`；最低位必须清零，否则会在半字边界取指。JAL 的目标是 `pc + immJ`，写回 `pc + 4`。这三个目标在 `nextPc` 的 mux 中汇合，顺序不能写反。

== （十一）单周期的关键路径

单周期处理器的时钟周期由最长组合路径决定：`PC` → 指令存储器 → 译码/控制 → 寄存器堆读 → ALU → 数据存储器 → 写回选择 → 寄存器堆写口。课程仿真用理想存储器，路径里没有真实的存储器延迟；上板后指令/数据存储器的访问时间会进入这条路径。理解这一点比单纯提高时钟频率更重要：如果关键路径在访存，先优化存储器接口，而不是加流水级。

= 三、对讲义中思考题的理解和回答

== 思考题 1：寄存器堆是组合电路还是时序电路？

寄存器堆同时包含两类电路。寄存器组本身是时序逻辑：只有时钟上升沿到来时才更新；读选择网络是组合逻辑：地址变化后，读数据立即变化。因此寄存器堆的“读”是异步的，“写”是同步的。这个划分决定了它在单周期 CPU 中的用法：指令在同一拍内读操作数、算结果，结果在下一拍上升沿写回。

== 思考题 2：为什么读 0 号寄存器要返回 0，写 0 号要被忽略？

RISC-V 规定 x0 恒为 0。读口必须把地址 0 单独映射到常数 0；写口必须屏蔽地址 0，否则写 0 会改变存储内容，虽然读口暂时遮住，但会留下隐藏状态。把 0 号从寄存器数组中移除，既保证语义，也省掉一个 32 位寄存器。

== 思考题 3：ALU 的“未定义”输出应该怎么实现？

“未定义”表示该标志在该操作下没有意义，不表示电路可以输出任意值。实现选择输出 0，保证仿真和综合后的行为一致，并让下游逻辑不需要处理 X。testbench 只在 ADD/SUB 时检查 `CarryOut`、`Overflow`；其他操作只检查 `Result` 和 `Zero`。

== 思考题 4：为什么可以只用一套加法器完成 ADD、SUB 和 SLT？

补码减法 `A - B` 等于 `A + ~B + 1`，所以加法和减法可以共用同一个加法器，只改变第二个操作数和进位输入。SLT 的核心也是比较：无符号小于可以用前缀比较器得到，有符号小于只需要在符号位不同时取 `A` 的符号位。三种操作共享进位/比较结构，避免了为每条指令各建一套运算电路。

== 思考题 5：为什么 ALU 里不能用 `-` 和 `<`？

Verilog 的 `-` 和 `<` 会推断出额外的减法器和比较器，和“加、减、比较共用一套加法器”的实验要求冲突；不同综合工具对这些运算符的资源和时序也不完全一致。用 `A + ~B + 1` 和显式的前缀比较器，可以把电路结构写在源码里，便于分析关键路径和资源。

== 思考题 6：`printf.c` 里的 `volatile` 有什么作用？

UART 的发送队列和状态寄存器会被硬件异步修改，程序每次读状态都必须重新访问 MMIO 地址。如果指针或状态变量不加 `volatile`，编译器可以把第一次读到的值缓存在寄存器里，后续循环一直使用旧值，导致等待队列空/满的判断失效；也可能把重复的写合并或删除。加上 `volatile` 后，每次访问都会生成真实的 load/store，顺序也由编译器保留。删掉 `volatile` 后，常见的现象是打印卡死或输出丢失，具体取决于优化级别。

== 思考题 7：单周期处理器的时钟周期由哪条路径决定？

由最长的组合路径决定，通常是 `PC → 指令存储器 → 译码 → 寄存器堆读 → ALU → 数据存储器 → 写回 → 寄存器堆`。其中指令存储器和数据存储器的访问延迟、ALU 的进位链和寄存器堆的读选择网络是主要部分。缩短周期的办法包括流水化、把存储器访问拆成多拍、缩短 ALU 关键路径；单纯提高时钟频率只会让这条路径更难收敛。

== 思考题 8：为什么 JALR 的目标地址要清最低位？

RISC-V 的指令地址至少按半字对齐，JALR 的目标是 `(rs1 + immI) & ~1`。如果最低位不清零，处理器可能从一个奇数地址取指，取出的指令字节错位。实现里用 `aluResult & ~32'h1` 得到目标地址；JAL 和分支目标的立即数本身已经保证最低位为 0，不需要额外处理。

== 思考题 9：为什么分支目标要用单独的加法器？

分支指令在同一拍里要完成两件事：ALU 比较两个操作数，以及计算 `pc + immB`。如果两者都塞进 ALU，就需要两个组合结果，单周期内无法复用同一个加法器。实现让 ALU 负责比较，另用一个 32 位加法器算分支目标；代价是一个加法器，换来的是分支和 ALU 可以在同一拍并行完成。

== 思考题 10：为什么 ALU 可以同时承担地址计算和运算？

Load/store 的地址是 `rs1 + imm`，JAL/JALR/AUIPC 的目标也与加法有关，和 R/I 型算术共用同一套加法器。控制单元通过 `aluASel`、`aluBSel` 选择 ALU 的输入：普通运算用 `rs1/rs2` 或 `rs1/immI`，地址计算用 `rs1/immS`，JAL/AUIPC 用 `PC/imm`。这样不需要为访存和跳转各建一个加法器，数据通路的资源更省。
