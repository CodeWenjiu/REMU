#import "lab-report.typ": lab-report, lab-table, dbox, darrow

#show: lab-report.with(
  lab-num: 2,
  lab-name: "单周期 RISC-V 处理器",
)

= 一、逻辑电路结构与仿真波形

本实验在实验项目 1 的寄存器堆和 ALU 之上实现一个 32 位单周期 RISC-V 处理器。处理器在一个时钟周期内完成取指、译码、读寄存器、执行、访存和写回；PC 是唯一的体系结构状态，指令存储器按 PC 异步读出指令，数据存储器在同一个周期内完成读写。实现覆盖 RV32I 的整数运算、移位、加载/存储、分支、JAL/JALR、LUI 和 AUIPC；不包含 CSR、中断和系统指令。

== （一）总体结构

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

== （二）立即数与译码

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

== （三）访存与写回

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

#figure(
  image("assets/cpu_store.svg", width: 100%),
  caption: [连续 store：`PC` 从 `0x48` 递增到 `0x60`，`MemWrite` 在每条 store 指令的周期为 1，`Address` 按字节偏移落在 `0x3ff8`–`0x3ffc`；`Write_strb` 从单字节掩码变为 `0xf`，最后一笔写数据 `0x14`。],
) <fig-cpu-store>

#figure(
  image("assets/cpu_load.svg", width: 100%),
  caption: [Load：`MemRead` 为 1 时 `Address` 给出数据地址，`Read_data` 在同一周期返回，随后经写回选择进入寄存器堆。],
) <fig-cpu-load>

== （四）验证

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

== （一）指令存储器是异步读的

课程 testbench 用 `assign Instruction = imem[PC[11:2]]` 把指令存储器做成组合读，因此处理器不能在取指阶段等待时钟沿。实现把 PC 作为唯一的时序状态，指令译码、寄存器读、ALU、访存和写回全部放在同一拍；如果按多周期思路加一个“取指完成”状态，反而会破坏单周期的 trace 对齐。

== （二）黑盒模块与文件列表

`alu`、`reg_file`、`shifter` 是实验项目 1 的独立模块，处理器的 dump 只声明它们，不把模块体内联进来；文件列表里仍然保留各自的源文件。课程 testbench 还按名字检查 `RF_wen`、`RF_waddr`、`RF_wdata`，所以生成 RTL 时必须保留这些中间信号的名字。最初把寄存器堆直接内联后，testbench 看不到这三个信号，trace 对不上；改成黑盒实例并保留名字后恢复。

== （三）0 号寄存器与复位

寄存器堆接口没有复位，x0 由寄存器堆内部硬连线为 0；处理器只在 `rst` 时把 PC 清 0，不复位寄存器堆。因此程序必须自己初始化要用的寄存器，不能依赖寄存器堆的初值。课程基准在启动代码里完成初始化；自测程序也只读自己写过的寄存器。

== （四）字节/半字访存

Load/store 最容易出错的是地址偏移和数据对齐。`Read_data` 是字对齐的，LB/LH 需要先右移 `8 × Address[1:0]` 位，再做符号扩展；LBU/LHU 做零扩展。Store 需要把 `rs2` 左移同样的位数，并把 `Write_strb` 左移 `Address[1:0]`，否则字节写会落到错误的通道。波形中连续 store 的 `Write_strb` 从单字节掩码变成 `0xf`，就是这一逻辑的体现。

== （五）分支与跳转目标

分支指令用 ALU 的 `Zero` 和结果最低位判断相等/小于，分支目标用单独的加法器计算 `pc + immB`，因为 ALU 正在做比较，不能在同一拍再算一次地址。JALR 的目标是 `(rs1 + immI) & ~1`；最低位必须清零，否则会在半字边界取指。JAL 的目标是 `pc + immJ`，写回 `pc + 4`。这三个目标在 `nextPc` 的 mux 中汇合，顺序不能写反。

== （六）单周期的关键路径

单周期处理器的时钟周期由最长组合路径决定：`PC` → 指令存储器 → 译码/控制 → 寄存器堆读 → ALU → 数据存储器 → 写回选择 → 寄存器堆写口。课程仿真用理想存储器，路径里没有真实的存储器延迟；上板后指令/数据存储器的访问时间会进入这条路径。理解这一点比单纯提高时钟频率更重要：如果关键路径在访存，先优化存储器接口，而不是加流水级。

= 三、对讲义中思考题的理解和回答

== 思考题 1：`printf.c` 里的 `volatile` 有什么作用？

UART 的发送队列和状态寄存器会被硬件异步修改，程序每次读状态都必须重新访问 MMIO 地址。如果指针或状态变量不加 `volatile`，编译器可以把第一次读到的值缓存在寄存器里，后续循环一直使用旧值，导致等待队列空/满的判断失效；也可能把重复的写合并或删除。加上 `volatile` 后，每次访问都会生成真实的 load/store，顺序也由编译器保留。删掉 `volatile` 后，常见的现象是打印卡死或输出丢失，具体取决于优化级别。

== 思考题 2：单周期处理器的时钟周期由哪条路径决定？

由最长的组合路径决定，通常是 `PC → 指令存储器 → 译码 → 寄存器堆读 → ALU → 数据存储器 → 写回 → 寄存器堆`。其中指令存储器和数据存储器的访问延迟、ALU 的进位链和寄存器堆的读选择网络是主要部分。缩短周期的办法包括流水化、把存储器访问拆成多拍、缩短 ALU 关键路径；单纯提高时钟频率只会让这条路径更难收敛。

== 思考题 3：为什么 JALR 的目标地址要清最低位？

RISC-V 的指令地址至少按半字对齐，JALR 的目标是 `(rs1 + immI) & ~1`。如果最低位不清零，处理器可能从一个奇数地址取指，取出的指令字节错位。实现里用 `aluResult & ~32'h1` 得到目标地址；JAL 和分支目标的立即数本身已经保证最低位为 0，不需要额外处理。

== 思考题 4：为什么分支目标要用单独的加法器？

分支指令在同一拍里要完成两件事：ALU 比较两个操作数，以及计算 `pc + immB`。如果两者都塞进 ALU，就需要两个组合结果，单周期内无法复用同一个加法器。实现让 ALU 负责比较，另用一个 32 位加法器算分支目标；代价是一个加法器，换来的是分支和 ALU 可以在同一拍并行完成。

== 思考题 5：为什么 ALU 可以同时承担地址计算和运算？

Load/store 的地址是 `rs1 + imm`，JAL/JALR/AUIPC 的目标也与加法有关，和 R/I 型算术共用同一套加法器。控制单元通过 `aluASel`、`aluBSel` 选择 ALU 的输入：普通运算用 `rs1/rs2` 或 `rs1/immI`，地址计算用 `rs1/immS`，JAL/AUIPC 用 `PC/imm`。这样不需要为访存和跳转各建一个加法器，数据通路的资源更省。
