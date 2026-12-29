#import "../lab-report.typ": lab-report, lab-table, dbox, darrow

#show: lab-report.with(
  lab-num: 3,
  lab-name: "面向大模型的软硬协同加速",
  hours: 30,
)

= 一、逻辑电路结构与仿真波形

本实验分两个任务：任务一用 Vitis HLS 实现支持 INT8 输入的矩阵乘法加速器 `C = A × B`；任务二把 DistilBERT 的 Q/K/V 线性层替换为 INT8 量化模型加 FPGA 矩阵乘。加速器的端口、矩阵布局和量化流程按讲义给定。实现位于 `acc/mmult/mmult_accel.cpp` 和 `acc/cdma/src/Quant_distilBERT.py`，下面只描述实现与验证。

== （一）矩阵乘法加速器接口

#lab-table(
  columns: (1.2fr, 0.8fr, 1.5fr, 2.5fr),
  table.header([端口], [方向], [类型], [说明]),
  [`A`], [输入], [`int8_t *`], [矩阵 A，行主序，N×K],
  [`B`], [输入], [`int8_t *`], [矩阵 B，行主序，K×M],
  [`C`], [输出], [`int32_t *`], [矩阵 C，行主序，N×M],
  [`N` / `K` / `M`], [输入], [`int`], [三个维度，运行时可配],
  [`update_A`], [输入], [`int`], [1 重新装载 A，0 复用片上 A],
)

加速器支持的最大尺寸由 `MAX_N = 64`、`MAX_K = 768`、`MAX_M = 768` 限定，输入为 INT8，累加和输出为 INT32。`A`、`B`、`C` 分别绑定到独立的 `m_axi` bundle，参数和 `return` 绑定到 `s_axilite`。`A` 在函数内用 `static` 数组保存，跨调用保持；`update_A = 1` 时把 `A` 从 DDR 搬进 BRAM，`update_A = 0` 时直接复用上一次的 `A`。

== （二）分块与并行结构

矩阵乘的计算量是 `O(NMK)`，而片外访存的速度远低于乘法器。实现的思路是把 `B` 按列分块，每次只把一块 `B` 装进片上缓冲，再让这块数据在 `N` 行上反复使用；在同一个 `k` 上，`A_bram[i][k]` 只读一次，同时广播给 32 个乘加通道。

#figure(
  block(width: 100%, inset: 5pt, stroke: 0.5pt + luma(180), radius: 2pt)[
    #grid(
      columns: (1.1fr, auto, 1.2fr, auto, 1.1fr),
      gutter: 3mm,
      align: horizon,
      dbox([DDR 中的 `A`\\ N×K，INT8]),
      darrow(),
      dbox([`A_bram`\\ static，跨调用保持\\ `update_A` 控制重载]),
      darrow(),
      dbox([32 路乘加\\ `A_bram[i][k]` 广播]),
    )
    #v(3mm)
    #grid(
      columns: (1.1fr, auto, 1.2fr, auto, 1.1fr),
      gutter: 3mm,
      align: horizon,
      dbox([DDR 中的 `B`\\ K×M，INT8]),
      darrow(),
      dbox([`B_tile`\\ K×32，完全分区\\ 每列一个读口]),
      darrow(),
      dbox([`acc[32]`\\ INT32 累加\\ 写回 `C`]),
    )
  ],
  caption: [矩阵乘加速器的数据通路：A 持久化，B 按 32 列分块，列方向 32 路并行],
) <fig-mmult-datapath>

核心循环如下。外层 `m_block` 按 `BLOCK_M = 256` 列分块，内层 `m_tile` 每次取 `TILE_SIZE = 32` 列；`B_tile` 的列维完全分区，32 个乘加通道各自读一列。`k` 循环加 `PIPELINE II=1`，每个周期推进一个 `k`；`j` 循环加 `UNROLL`，一个周期内完成 32 个乘加。尾部不足 32 列时把 `B_tile` 的无效列补 0，写回 `C` 时只写有效列。

```cpp
static DTYPE_IN A_bram[MAX_N][MAX_K];
#pragma HLS BIND_STORAGE variable=A_bram type=ram_2p impl=bram

static DTYPE_IN B_tile[MAX_K][TILE_SIZE];
#pragma HLS ARRAY_PARTITION variable=B_tile complete dim=2

if (update_A) {
  copy_A:
  for (int i = 0; i < N; i++)
    for (int k = 0; k < K; k++) {
      #pragma HLS PIPELINE II=1
      A_bram[i][k] = A[i * K + k];
    }
}

for (int m_block = 0; m_block < M; m_block += BLOCK_M) {
  int block_cols = (M - m_block < BLOCK_M) ? (M - m_block) : BLOCK_M;
  for (int m_tile = 0; m_tile < block_cols; m_tile += TILE_SIZE) {
    int tile_cols = (block_cols - m_tile < TILE_SIZE)
                      ? (block_cols - m_tile) : TILE_SIZE;
    int col_base = m_block + m_tile;

    load_B:
    for (int k = 0; k < K; k++) {
      #pragma HLS PIPELINE II=1
      for (int j = 0; j < TILE_SIZE; j++) {
        #pragma HLS UNROLL
        B_tile[k][j] = (j < tile_cols)
                         ? B[k * M + col_base + j] : (DTYPE_IN)0;
      }
    }

    for (int i = 0; i < N; i++) {
      int32_t acc[TILE_SIZE];
      #pragma HLS ARRAY_PARTITION variable=acc complete dim=1
      for (int j = 0; j < TILE_SIZE; j++) {
        #pragma HLS UNROLL
        acc[j] = 0;
      }
      mac:
      for (int k = 0; k < K; k++) {
        #pragma HLS PIPELINE II=1
        DTYPE_IN a = A_bram[i][k];
        for (int j = 0; j < TILE_SIZE; j++) {
          #pragma HLS UNROLL
          acc[j] += (int32_t)a * (int32_t)B_tile[k][j];
        }
      }
      for (int j = 0; j < TILE_SIZE; j++) {
        #pragma HLS UNROLL
        if (j < tile_cols) C[i * M + col_base + j] = acc[j];
      }
    }
  }
}
```

按 10 ns 时钟（`script.tcl` 中的 `create_clock -period 10`）和 32 路乘加估算，一个周期完成 32 次乘加，峰值吞吐为 `32 / 10 ns = 3.2 GMAC/s`，折合 `6.4 GFLOP/s`。以 `N = 64`、`K = M = 768` 为例，乘加次数为 `64 × 768 × 768 = 3.77 × 10^7`，仅计算部分约 `1.18 × 10^6` 周期，即 11.8 ms；实际周期还要加上 `B_tile` 装载和 `C` 写回的访存时间。这个数字是设计预算，综合后的时序和资源占用以 SERVE 生成的 `mmult_accel_csynth.rpt` 为准。

== （三）C 功能仿真

课程 testbench 用确定性伪随机数生成 `A` 和三个权重矩阵 `B_q`、`B_k`、`B_v`，覆盖 `N = 16 / 32 / 64`、`K = M = 768` 三组尺寸。每组先算软件参考结果 `reference_mmult`（64 位累加，避免中间溢出），再调用加速器：Q 投影用 `update_A = 1` 装载 A，K/V 投影用 `update_A = 0` 复用 A，最后逐元素比较 `C_hw` 和 `C_sw`。

C 仿真的输出如下，三组尺寸、每组三个投影全部通过：

```
Running test case 2: N = 64, K = 768, M = 768
   Computing Q projection...
   Q projection Passed.
   Computing K projection...
   K projection Passed.
   Computing V projection...
   V projection Passed.
Test case 2 Passed.
All test cases Passed.
```

另外补了一个不整除的边界自测：`N = 3`、`K = 5`、`M = 37`，第一遍用 `update_A = 1`，第二遍换一组 `B`、用 `update_A = 0` 复用 A。两组结果都与软件参考一致，说明 32 列尾部的补零、`m_block`/`m_tile` 的边界处理以及 A 的跨调用保持都正确。

上面的结果来自 C 功能仿真，验证的是算法和数据布局；`csynth_design` 的资源、时序报告和 RTL 协同仿真波形由 SERVE 的 `mmult_bit_gen` 任务生成。

== （四）DistilBERT 的量化与集成

#[
  #set par(justify: false)
  模型选用 `distilbert-base-uncased-finetuned-sst-2-english`，用 `torch.quantization.quantize_dynamic` 把 `nn.Linear` 替换为动态量化层，权重类型为 `torch.qint8`。动态量化只离线压缩权重，激活在每次前向时按 `act_scale` 临时量化；矩阵乘用 INT8 输入、INT32 累加，最后反量化回 FP32 并加回 FP32 bias。
]

`FPGAQuantizedLinear` 负责把一个量化线性层接到加速器上。初始化时从量化层取出 `weight().int_repr()`、`q_scale()`、`q_zero_point()`，把权重转置成 `(in_features, out_features)`，也就是加速器要求的 `K × M` 布局，并保证 NumPy 数组连续；`effective_scale = act_scale × weight_scale` 用于反量化。前向时把输入按 `x / act_scale` 量化、截断到 `[-128, 127]`，把 A/B/C 的地址传给 `call_fpga`，再把 INT32 结果乘 `effective_scale`、加 bias。

```python
self.weight_int8 = self.weight_int8_tensor.cpu().numpy().T
self.weight_int8 = np.ascontiguousarray(self.weight_int8)
self.effective_scale = self.act_scale * self.weight_scale

x_int8 = torch.clamp(torch.round(x_flat / self.act_scale), -128, 127).to(torch.int8)
x_np = np.ascontiguousarray(x_int8.cpu().numpy().astype(np.int8))

call_fpga(A_buf, W_buf, C_buf, self.accel_ptr, N,
          self.hidden_size, self.hidden_size,
          update_A=int(self.update_A))

out_fp32 = C_int32.astype(np.float32) * self.effective_scale
if self.bias is not None:
    out_fp32 = out_fp32 + self.bias
```

DistilBERT 有 6 层 Transformer，每层有 Q、K、V 三个投影。Q 投影的输入是本层新的激活，`update_A = True`；K、V 投影复用同一个输入，`update_A = False`，只重新装载各自的权重矩阵。因此一次前向共有 `6 × 3 = 18` 次加速器调用，每次的形状是 `(L, 768) × (768, 768)`，`L` 为 token 数。

#figure(
  block(width: 100%, inset: 5pt, stroke: 0.5pt + luma(180), radius: 2pt)[
    #grid(
      columns: (1fr, auto, 1fr, auto, 1fr),
      gutter: 3mm,
      align: horizon,
      dbox([FP32 激活\\ `x_flat`]),
      darrow(),
      dbox([量化\\ `round(x / act_scale)`\\ INT8]),
      darrow(),
      dbox([FPGA 矩阵乘\\ `(L,768) × (768,768)`\\ INT32 累加]),
    )
    #v(3mm)
    #grid(
      columns: (1fr, auto, 1fr, auto, 1fr),
      gutter: 3mm,
      align: horizon,
      dbox([INT32 结果\\ `C_int32`]),
      darrow(),
      dbox([反量化 + bias\\ `C × effective_scale + bias`]),
      darrow(),
      dbox([FP32 输出\\ 送回 Transformer]),
    )
  ],
  caption: [`FPGAQuantizedLinear` 的量化、加速与反量化流程],
) <fig-bert-flow>

按代码中的形状估算，每次调用搬运权重 `768 × 768 = 589,824` 字节，18 次调用约 10.1 MiB；Q 投影每次搬运激活 `L × 768` 字节，6 次约 0.3 MiB（按 `L = 64` 计）；输出 `L × 768 × 4` 字节，18 次约 3.4 MiB。权重搬运占访存的主要部分，而每次调用只做一次 `L × 768 × 768` 的乘加，因此端到端性能受 AXI 带宽和每次调用的启动/同步开销限制。讲义把这一点列为软硬协同的主要瓶颈，后续可以用更大的权重分块复用、DMA 和双缓冲来降低。

= 二、实验过程中遇到的问题、思考过程及解决方法

== （一）`B` 的行主序与 tile 读取

加速器的 `B` 是行主序 `K × M`，元素 `B[k][j]` 的地址是 `k * M + j`。按 32 列切 tile 后，每次读的是每一行连续的 32 字节，跨行 stride 为 `M`。实现直接把 tile 读成 `B_tile[k][j]`，不额外做转置；如果把 `B` 先转置成 `M × K`，会增加一次全矩阵写回，得不偿失。

== （二）尾部不足 32 列

`M` 不一定是 32 的倍数。如果在乘加循环里对 `j` 加条件，流水线会被条件打断。实现把 `B_tile` 的无效列补 0，乘加仍按固定的 32 路执行，写回时再用 `j < tile_cols` 屏蔽。这样循环 trip count 固定，`II=1` 不被破坏。

== （三）A 的持久化与 `update_A`

`A_bram` 用 `static` 保存，`update_A = 1` 时才从 DDR 重载。Q 投影的输入是新的激活，必须重载；K/V 投影的输入与 Q 相同，直接复用。这个约定把 A 的搬运次数从 3 次降到 1 次。需要注意 `update_A = 0` 时不能改变 `N`、`K`，否则片上 A 的形状与本次调用不一致；testbench 三组用例在每组内部保持 `N/K` 不变，正是这个原因。

== （四）INT8 输入与 INT32 累加

`int8_t` 的取值范围是 `[-128, 127]`，两个 INT8 相乘的结果最大约 16K，但 `K = 768` 的累加会超出 16 位。实现把乘积累加到 `int32_t`，`C` 也是 `int32_t`。如果累加器用 `int8_t` 或 `int16_t`，大矩阵会静默溢出，而 testbench 的软件参考用 64 位累加，能稳定暴露这个问题。

== （五）并行读端口与数组分区

32 路乘加要求同一个周期读出 `B_tile[k][0..31]`。如果 `B_tile` 仍是一块普通 BRAM，32 个读地址会争用有限的端口，HLS 只能把 `II` 拉大。实现用 `ARRAY_PARTITION complete dim=2` 把 32 列拆成 32 个 bank，每个 bank 一个读口；`acc` 用 `complete dim=1` 拆成 32 个寄存器。分区之后 32 路乘加可以在一个周期内完成。

== （六）循环顺序与数据复用

循环写成 `m_block → m_tile → i → k`，`B_tile` 在每个 `m_tile` 只装载一次，然后被 `N` 行复用；`A_bram[i][k]` 在 `k` 循环里被 32 个通道广播。如果把 `i` 放到最外层，`B_tile` 会被每个 `i` 重新装载，片上缓冲的复用就消失了。这个顺序是用片上带宽换片外带宽的关键。

== （七）PYNQ 缓冲区的连续性与同步

`call_fpga` 只接收裸地址，NumPy 数组必须是 C 连续的；非连续数组（例如转置后的视图）会把错误的地址传给加速器。实现里对 `weight_int8` 和 `x_np` 都调用了 `np.ascontiguousarray`。另外，输入缓冲在启动加速器前要 flush，输出缓冲在完成后要 invalidate；否则 CPU 缓存中的旧数据会覆盖 DMA 写回的结果，或者加速器读到尚未写回 DDR 的输入。

== （八）量化层的权重布局

PyTorch 的 `Linear.weight` 形状是 `(out_features, in_features)`，而加速器的 `B` 要求 `K × M = in_features × out_features`。实现取 `int_repr()` 后转置，再保证连续。转置只改变索引，不改变数值；如果忘记转置，矩阵乘的维度会对不上，或者结果在语义上是 `W^T x` 而不是 `W x`。

== （九）端到端加速比与数据搬运

单次矩阵乘的加速比不能直接等于端到端推理的加速比。每次 `FPGAQuantizedLinear` 调用都要把权重从 DDR 搬到片上，Q/K/V 之外还有 LayerNorm、注意力 softmax、FFN 等层仍在 CPU 上执行；按 Amdahl 定律，未加速部分会限制总收益。实现用 `update_A` 省掉了 K/V 的激活搬运，但权重仍然每次搬运；进一步的办法是把权重常驻片上、用 DMA 做双缓冲，或者把 FFN 也接到加速器上。

= 三、对讲义中思考题的理解和回答

== 思考题 1：为什么矩阵乘法适合分块？

矩阵乘的每个输出元素需要 `K` 次乘加，朴素实现会让同一块 `A`/`B` 数据在片外和片内之间反复移动。分块把大矩阵切成能装进片上存储的小块，块内的数据被多次复用，片外访存量从 `O(NMK)` 降到接近 `O(NK + KM + NM)`。分块大小由片上 BRAM 容量和并行度共同决定。

== 思考题 2：循环展开（unroll）和流水线（pipeline）有什么区别？

展开是空间并行：把循环体复制多份，同一周期内同时执行多个操作，代价是更多乘法器、寄存器和布线资源。流水线是时间并行：把循环体拆成多级，不同迭代的不同级同时工作，`II=1` 表示每个周期接收一个新迭代。展开决定“一个周期做多少”，流水线决定“多久接收一个新迭代”；两者可以叠加，但都受 DSP、BRAM 端口和时钟周期限制。

== 思考题 3：为什么 `B_tile` 要完全分区？

32 路乘加在同一个周期读取 `B_tile[k][0..31]`。普通 BRAM 只有有限的读端口，32 个不同的读地址无法在一个周期完成。按列完全分区后，每一列是独立的 bank，32 个 bank 可以并行读出 32 个操作数。分区的代价是更多小 BRAM 和更复杂的布线，但这是列方向并行的前提。

== 思考题 4：为什么把 A 持久化在片上？

Transformer 的 Q/K/V 投影共享同一个输入激活。Q 投影把 A 装进 BRAM，K/V 投影只换权重、不换 A，可以省掉两次 `L × 768` 的激活搬运和相应的启动开销。`update_A` 就是这个复用的控制位：1 表示本次输入的 A 与片上不同，需要重载；0 表示沿用上一次的 A。

== 思考题 5：为什么输入用 INT8、累加用 INT32？

INT8 把权重和激活的存储、带宽减半，乘法器也可以做得更小。两个 INT8 的乘积在 16 位以内，但 `K = 768` 的累加会超出 16 位，所以累加器必须用 INT32。INT32 的加法链比浮点加法便宜，量化后的模型在 INT32 中累加是精确的，误差只来自量化本身。

== 思考题 6：HLS 与手写 Verilog 各适合什么场景？

HLS 用 C/C++ 描述算法，由工具完成调度、绑定和流水线化，适合矩阵乘、卷积这类规则的计算密集循环，迭代速度快，参数（tile 大小、并行度）容易调整。手写 Verilog 对时序、握手和存储层次的的控制更直接，适合接口复杂、时序紧张或需要精确控制资源的设计。本实验的加速器是规则循环，HLS 的 `PIPELINE`/`UNROLL`/`ARRAY_PARTITION` 正好对应分块和并行这两个优化点。

== 思考题 7：为什么端到端加速比通常小于矩阵乘本身的加速比？

一次推理中只有 Q/K/V 投影被卸载到 FPGA，LayerNorm、softmax、FFN 和分类头仍在 CPU 上；即使矩阵乘部分无限快，总时间也不会低于未加速部分。Amdahl 定律给出上限 `1 / ((1 - p) + p / s)`，其中 `p` 是被加速部分的比例。此外，每次调用都有数据搬运、寄存器配置和同步开销，实际收益还会低于这个上限。

== 思考题 8：量化误差从哪里来？

动态量化把 FP32 权重离线压成 INT8，把 FP32 激活在运行时按 `act_scale` 量化。误差来自两次舍入：权重量化时的 `round(w / w_scale)`，以及激活量化时的 `round(x / act_scale)`。反量化用 `int32 × (act_scale × w_scale)`，不再引入额外误差。`act_scale` 越大，激活的动态范围保留得越多，但小值的相对误差也越大；讲义用校准集的最大绝对值或 99.9 分位数来确定这个尺度。

== 思考题 9：为什么 Q 的 `update_A` 是 1，K/V 是 0？

Q、K、V 三个投影的输入是同一个激活矩阵 `X`，区别只在权重 `W_q`、`W_k`、`W_v`。第一次调用（Q）把 `X` 装进片上 BRAM，后两次（K/V）复用；如果 K/V 也置 1，同一个 `X` 会被重复搬运三次，浪费带宽。这个优化成立的前提是三个投影在同一个层内连续调用，且 `X` 的 `N/K` 不变。

== 思考题 10：如何进一步提高这个加速器的吞吐？

可以从四个方向入手：增大列方向的并行度（`TILE_SIZE` 从 32 提到 64），代价是更多 DSP 和 B_tile 端口；用双缓冲让 `B_tile` 的装载与乘加重叠，隐藏装载时间；把权重常驻片上或使用 DMA，减少每次调用的权重搬运；把 FFN 等更多层卸载到 FPGA，提高被加速部分的比例。每个方向都要用综合后的资源、时序和端到端测量来评估，不能只看峰值算力。
