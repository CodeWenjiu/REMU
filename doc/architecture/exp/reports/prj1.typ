#import "lab-report.typ": lab-report, lab-table, dbox, darrow

#show: lab-report.with(
  lab-num: 1,
  lab-name: "寄存器堆与算术逻辑单元",
)

= 一、逻辑电路结构与仿真波形

本实验实现课程接口的 32×32 位寄存器堆和 32 位算术逻辑单元。寄存器堆由时序的寄存器组与组合的读选择网络组成，写口在时钟上升沿更新；ALU 是纯组合逻辑，结果和标志位都在同一个组合路径上产生。两个模块都用课程 testbench 的行为级参考模型逐拍比对，另外用自测覆盖参考模型未覆盖的操作。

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

#figure(
  image("assets/reg_write.svg", width: 100%),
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

#figure(
  image("assets/alu_add.svg", width: 100%),
  caption: [ADD 组：`0xffffffff + 0xffffffff = 0xfffffffe`，`CarryOut = 1`；`0x80000000 + 0xffffffff = 0x7fffffff`，两个操作数同为负数、结果为正，`Overflow = 1`。],
) <fig-alu-add>

#figure(
  image("assets/alu_slt.svg", width: 100%),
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
