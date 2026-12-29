# Benchmark 测量契约 v0.1（草案）

本文定义基准对象必须提供什么、一次运行怎么测、以及两份结果在什么条件下才允许比较。它是横向比较的技术内核；负载、runner 和一致性测试是遵循它的另外三个工件。

状态：草案。标了 **待定** 的章节尚未实现，其中的数值可能变化。

## 1. 测什么

固定裸机程序的**一个控制步**：程序自己发出的两个 step marker 之间的拍数。一次运行报告：

- 每步拍数的分布（中位数、p99、最大值）与抖动；
- 在声明的目标频率下的超时率；
- 周期花在哪（取指等待、数据等待、计算）；
- 每步的总线流量（字节数、事务数、平均等待）。

单位是**对象时钟的拍**。只有在声明了时钟（第 5 节）时才换算成频率。基准不以 IPC 为主指标，IPC 只作为上下文。

## 2. 对象

基准对象是藏在一个固定边界后面的设计。边界恰好是：

| 端口 | 方向 | 形状 |
|---|---|---|
| `clock` | 输入 | 一根时钟 |
| `reset` | 输入 | 高有效；不要求同步释放 |
| `ibus` | 主 | `LiteBusRO`（地址、user、id；响应 data、user、id） |
| `dbus` | 主 | `LiteBusRW`（地址、数据、写使能、字节选通、user、id） |
| `commit_msg` | 输出 | `Valid[CommitTrace]`（可选，见下面的 `difftest`） |

`CommitTrace` 携带 `next_pc`、`rd_index`、`rd_value`、`is_mmio`、`csr_valid`、`csr_addr`、`csr_data`。程序访问的所有窗口（RAM、定时器、UART、设备）都通过这两条总线回答；桥接流里对象没有别的端口。

nzea 侧的对象就是普通 dump：`--target core` 或 `--target tile`。core 顶层的总线替身固定一拍回答，平台存储路径只存在于 tile；没有单独的 bench target 或 bench top。

没有中断输入。需要定时器或外部中断的负载不在 v0.1 范围内；有中断的核把中断线接 0。

### 合法对象规则

1. 外部核到这个边界的适配器是对象的一部分。它必须是组合的；如果加了寄存器，必须在结果里申报它的成本。为了"把协议接上"而加的流水级属于性能改动，必须报告。
2. cache、预测器、预取器和 outstanding（未完成请求）上限都属于被测设计。它们必须在对象配置里声明，并与 RTL 一致。
3. 对象不得观察或响应 step marker。marker 是一次普通的体系结构写，不是旁路通道。
4. 单一始终域。复位极性是边界的，不是核的。

## 3. Step 边界

一步由平台上的一个普通设备 `BenchTimer` 划分。它是真实 RTL（两种 flow 相同），不是核的一部分，也不是仿真器的一部分：

| 偏移 | 访问 | 语义 |
|---|---|---|
| `+0x0` | 写 | START：运行计数器清零并开始 |
| `+0x4` | 写 | STOP：锁存本次区间并更新聚合量 |
| `+0x8` | 读 | steps |
| `+0xc` | 读 | last（cycles） |
| `+0x10` | 读 | max（cycles） |
| `+0x14` | 读 | min（cycles） |
| `+0x18` | 读 | sum（cycles） |

设备的窗口在平台地址映射里声明（当前 `0x0020_0000`，32 字节）。聚合量同时以普通 `stat_*` 计数器暴露，宿主读它们的方式与读任何其他计数器相同：没有 DPI 调用、没有特殊寄存器值、没有仿真器策略。复位后的第一对 START/STOP 是 warmup，不计入聚合量。

每步区间的分布以 32 个普通计数器 `stat_..._bench_timer_bucket_NN` 导出：桶 `NN` 计区间落在 `[2^NN, 2^(NN+1))` 拍内的测量步，`NN = 31` 同时收纳 `>= 2^31` 的步。桶与聚合量同一时钟、同一 warmup 规则。

应用每步在测量区间两侧各做一次普通存储。两次写走同一条总线，延迟相消。刻意排除的工作（遥测、等待下一个控制周期）放在区间之外，并在负载描述里说明。

## 4. 测量规则

1. **一个负载 = 一个 ELF + 一组参数。** 结果记录 ELF 的 SHA-256、参数、ISA 和编译选项（编译器、优化级别、库）。不同的构建或参数就是不同的负载。
2. **自检。** 程序验证自己的结果（校验和或退出码）。没有通过的运行不算结果。
3. **Warmup。** 丢弃第一步（冷 cache、冷分支历史）。一次运行至少测 16 步；报告的 `steps` 是实际测量的步数。
4. **确定性。** 同一对象的第二次运行必须复现同样的拍数。结果记录是否检查过这一点。
5. **时间基准是步数，不是墙钟。** 负载用步数 × 标称周期得到自己的模拟时间（`robot_arm` 的 `tick × TICK_MS`）；测量区间内不读任何时钟，包括 `mtime` 和 `HostTime`。两次相同运行必须给出相同的拍数。

## 5. 平台模型

只有在平台的时序被声明时，拍数才可比较。每份结果都要写明：

| 字段 | 含义 |
|---|---|
| `clock_hz` | 运行期间对象的时钟 |
| `bench_cycle` | 仿真器报告的对象时钟拍数，与对象同一时钟、同一起点 |
| `memory_latency_ns` | 存储路径的延迟，绝对时间；core 顶层一拍回答记为 0 |
| `memory_bandwidth_bytes_per_ns` | **待定**；没有强制模型时为 `null` |
| `model` | 模型的名称（`c1-ddr-typical`、`ideal` 等） |

延迟用纳秒而不是拍声明，这样不同时钟的两个对象面对的是同一块物理存储。harness 按对象时钟折算成拍，向上取整。

单板 DDR 路径的实测值是典型 230 ns（100 MHz 下 23 拍）、最坏 540 ns（100 MHz 下 54 拍）。`ideal` 表示只有一个回答寄存器、没有存储成本；用 `ideal` 测出的对象是上界，必须单独成行，不能和 `c1-ddr-typical` 的对象并列。

**待定：** 当前模型是施加到每次访问上的单一延迟。按窗口的延迟和带宽/排队上限是下一版的内容。

## 6. 统计与结果

结果是一个 JSON 对象，形状如下。对象无法提供的数值填 `null`，不得猜测。

```json
{
  "schema": "nzea-bench/1",
  "object": { "name": "nzea-tile", "kind": "tile", "source": "git:abc123" },
  "mode": "host-observed",
  "difftest": "full",
  "workload": {
    "name": "robot_arm",
    "args": "",
    "elf_sha256": "...",
    "isa": "riscv32i",
    "build": "clang 20, -O2, no libc"
  },
  "platform": {
    "clock_hz": 50000000,
    "bench_cycle": 0,
    "memory_latency_ns": 230,
    "memory_bandwidth_bytes_per_ns": null,
    "model": "c1-ddr-typical"
  },
  "measurement": {
    "steps": 32,
    "warmup_steps": 1,
    "cycles_per_step": { "mean": 0, "median": null, "p99": null, "max": 0, "min": 0 },
    "jitter": null,
    "deadline": { "rate_hz": 62.5, "miss_rate": 1.0, "overrun": 2.27 }
  },
  "attribution": { "fetch_wait": 0.0, "data_wait": 0.0, "compute": 0.0 },
  "bus": { "bytes_per_step": 0, "transactions_per_step": 0, "avg_wait_cycles": 0.0 },
  "notes": ""
}
```

`mode` 在 harness 读取设计内部计数器时为 `host-observed`，在程序自己读出计数器并上报时为 `on-platform`。`difftest` 在每条退休指令都与参考模型比较时为 `full`，否则为 `none`。**待定：** on-platform 的 ABI 尚未定义。

`platform.bench_cycle` 是仿真器自己的对象时钟计数（`cycle_count`），与设计内的 `stat_*_bench_timer_*` 同一时钟、同一起点；RTL 不再生成 `stat_bench_cycle`。

`deadline` 只对有标称控制周期的负载（目前 `robot_arm`）有意义；微基准填 `null`。

抖动的定义是 `p99 / 中位数`，除非结果里另作说明。`mean` 是 `sum / steps`，`max`/`min`/`last` 是设备的寄存器；中位数、p99 和抖动从 32 个 `bench_timer_bucket_NN` 计数器计算，报告写明是取桶边界还是桶内线性插值，两者最多相差一个桶宽。超时率是测量步中拍数超过 `clock_hz / rate_hz` 的比例；`overrun` 是平均拍数除以预算拍数——当所有步都超时（`miss_rate` 恒为 1）时，它是唯一还能区分的量。

## 7. 可比性

只有当以下各项全部一致时，两份结果才属于同一张表：

- `workload.elf_sha256` 与 `workload.isa`；
- `platform.memory_latency_ns` 与 `platform.model`；
- `mode` 与 `difftest`。

`clock_hz` 可以不同：拍数除以时钟后再比较，或者按上面的方式用绝对时间声明平台延迟。一个是实际运行的时钟、另一个是综合出来的 `Fmax`，这是两个不同的量，不得混排。

## 8. 一致性

第三方对象在通过一致性程序后即视为合法：

1. **总线**：先写后读返回写入的值；声明的 outstanding 上限被遵守；响应保持顺序。
2. **Marker**：一对 start/end 恰好产生一步；观察到的拍数非零，且与文档写明的采样点一致。
3. **Commit trace**（仅 `difftest: full`）：每条退休指令一个条目，按程序顺序，体系结构状态能被参考模型复现。
4. **复位**：复位释放后，对象从声明的启动地址取指。
5. **自检**：一致性程序自己的校验和匹配。

**待定：** 一致性程序及其 runner 尚未编写。

## 9. 负载套件 v0.1

负载按瓶颈分类，每个都用同一套 `BenchTimer` 区间与自检：

| 名称 | 瓶颈 | 一步的工作 |
|---|---|---|
| `null` | 循环与两次存储 | 一次加法，测量固定开销下界 |
| `compute` | ALU | 8192 次 LCG/xorshift 混合 |
| `stream` | 存储 | 4096 个字（16 KiB）的 volatile 读改写 |
| `robot_arm` | 传感总线 + 计算 | 一次完整控制步（扫描 + IK + 下发） |

前三个是微基准，`deadline` 为 `null`；它们的作用是把 `robot_arm` 的差异拆成计算、存储和固定开销三部分。

## 10. 版本

这是 v0.1。改变某个字段的含义、改变 marker 的值、或改变第 2–4 节的任何规则，都是新版本；结果携带产生它的版本号。
