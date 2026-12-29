# 外部对象（subject）契约 v0.1

本文定义外部 RTL 如何接进测量框架。一个 subject 是一个现成的设计加上一层薄壳，满足同一组边界条件后，用同一份负载、同一个 `BenchTimer`、同一套结果格式参与横向比较。

先按对象自己的说明准备外部源码，例如 [Ibex](ibex/README.md)。`just subject <name>` 可以单独装配 RTL。运行应用时，`backend=cosim sim-opt=target=<name>` 会按需装配、编译并加载 Verilator 模型。

## 1. 与 core / tile 的区别

`core`、`tile`、`fpga` 是 nzea 自己生成 RTL 的层级（Rust nzea DSL → CIRCT/MLIR → firtool）。`subject` 不生成被测设计：设计来自外部仓库，nzea 只提供边界 RTL、校验目录并整理成运行侧能加载的目录。

`subject` 的 ISA、顶层、复位 PC、时钟、存储模型和统计 schema 由 `subject.toml` 声明，无需配置内置核或 tile 的生成参数。

## 2. 目录

```
subjects/
  <name>/
    subject.toml
    filelist.f
    shim.sv
    <Name>Subject.stats.toml
    <checkout>/           外部仓库的 clone，不入库
```

`_template/` 是字段和文件形状的模板，不是可运行的对象。

| 文件 | 职责 |
|------|------|
| `subject.toml` | 对象的元数据：顶层、复位 PC、时钟、存储模型、schema 路径、外部仓库的出处 |
| `filelist.f` | RTL 源文件，一行一个，顺序即编译顺序；相对本目录 |
| `shim.sv` | 边界适配：外部核的原生接口 → 两条 LiteBus，并实例化 `BenchTimer` 和 `Clint` |
| `<Name>Subject.stats.toml` | 统计声明（schema v2），`design` 等于 `top` |

`filelist.f` 里以 `.sv` 结尾的条目参与编译，`.svh` 结尾的只复制到装配目录（它们是 `` `include `` 文件，单独编译会报错）。

## 3. `subject.toml`

```toml
schema = "nzea-subject/1"
name = "ibex"
top = "IbexSubject"
isa = "riscv32i"
filelist = "filelist.f"
stats = "IbexSubject.stats.toml"
clock_hz = 50000000
memory_latency_ns = 20
difftest = "none"
entry = 2147483648
notes = ""

[source]
repo = "https://github.com/lowRISC/ibex"
commit = "3d524f19ee8e464b3fb0e29c77dc9ff45934815a"
checkout = "ibex"
```

| 字段 | 类型 | 含义 |
|------|------|------|
| `schema` | string | 契约版本，当前固定 `nzea-subject/1` |
| `name` | string | 结果里的对象名，同一张表内唯一 |
| `top` | string | Verilator 顶层模块名 |
| `isa` | string | 运行负载时使用的 ISA，需与应用的 `target` 一致 |
| `filelist` | string | 相对路径，缺省 `filelist.f` |
| `stats` | string | 相对路径，必须存在；`design` 字段等于 `top` |
| `clock_hz` | integer | 驱动时钟；结果里的 `platform.clock_hz` |
| `memory_latency_ns` | integer，可省略 | 存储路径的绝对延迟声明；省略表示未知，结果里为 `null` |
| `difftest` | string | 外部对象固定 `"none"` |
| `entry` | integer | 复位后第一条指令的地址 |
| `notes` | string，可省略 | 自由文本，写进结果 |
| `source.repo` / `source.commit` / `source.checkout` | string | 外部仓库的出处，以及它在 subject 目录下的 clone 名 |

`entry` 是负载的入口，也就是平台约定的 `0x8000_0000`。被测设计的复位向量如果不在那里（Ibex 复位到 `boot_addr + 0x80`），偏差由 shim 吸收，负载链接到这个入口。

`memory_latency_ns` 省略时，这个对象只能和同样省略的对象比较；声明了就要和 RTL 的实际路径一致，不能拿一个数去凑另一张表。

## 4. 边界

`shim.sv` 的顶层端口只有两个，和 core / tile 的仿真顶层同一形状，因此同一个 Verilator 封装能加载三者：

| 端口 | 方向 | 含义 |
|------|------|------|
| `clock` | 输入 | 一根时钟 |
| `reset` | 输入 | 高有效，复位期间总线不接请求 |

对象内部有一条取指总线和一条数据总线，都是 LiteBus（地址与数据 32 位，user 4 位，id 1 位）：

| 总线 | 形状 |
|------|------|
| 取指 | `LiteBusRO`：addr、user、id；响应 data、user、id |
| 访存 | `LiteBusRW`：addr、wdata、wen、wstrb、user、id；响应 data、user、id |

这两条总线不引出顶层：它们接在 `IbusDpiDevice` 和 `BusDpiDevice` 上，由仿真器的 `bus_read` / `bus_write` 回答——和编译器给 core / tile 生成的替身是同一份 RTL、同样的宽度。回答是固定一拍：请求下一拍 rvalid，和 core 顶层的总线替身一致，因此 core / tile / 外部对象在存储模型上可以直接并列。

不要求 `commit_msg`：外部对象不参与 difftest。

shim 自己完成三件事：

1. 把外部核的取指和访存接到上面两条总线上；
2. 实例化 `BenchTimer`（基址 `0x0020_0000`）和 `Clint`（基址 `0x0200_0000`）；
3. 把这两个窗口从数据总线上分流，其余地址交给 `BusDpiDevice`。

`BenchTimer` 属于对象，不属于 harness。核内部不要观察 START/STOP；marker 只是两次普通存储。

## 5. 统计

`<Name>Subject.stats.toml` 使用 nzea 的 schema v2。最低要求是 `BenchTimer` 的 37 个计数器：

- `stat_bench_timer_steps`、`_last`、`_max`、`_min`、`_sum`；
- `stat_bench_timer_bucket_00` 到 `_31`。

其余计数器可选；加了就按 region 分组显示，不加不影响结果格式。

格式见 `_template/TemplateSubject.stats.toml`。要点：

- `schema = 2`；
- `design` 等于 `top`；
- 每个 counter 的 `source` 是声明它的模块名（小写标识符），`region` 是显示分组；
- `width` 不超过 64。

## 6. 装配与验证

`just subject <name>` 生成 `build/subject/<name>`：

1. 跑 `just dump --target subject`，得到边界 RTL（`IbusDpiDevice`、`BusDpiDevice`、`Clint`、`BenchTimer` 和 37 个计数盒子）；
2. 把 `filelist.f` 列出的文件和边界 RTL 一起平铺进该目录（重名即报错）；
3. 写一份只含裸文件名的 `filelist.f`，外加该对象的 `<Name>Subject.stats.toml`。

在仓库根目录运行下面的命令即可验证 Ibex。`cosim` 从 `subject.toml` 读取 `top`，并调用 Verilator 构建模型。

```nu
just run-app microbench target=riscv32i backend=cosim app-args=test sim-opt=target=ibex --batch
```

## 7. 可比性

一个 subject 的结果和 `core` / `tile` 同表，需要：

- 同一份负载源码，和同一 `isa`；
- 同一 `platform.clock_hz`，或按绝对时间换算；
- 同一 `platform.memory_latency_ns` 与 `model`；
- `difftest = "none"` 与其它 `none` 比，`full` 的单独成表。

`core` 的 1 拍总线替身是 `model = "ideal"`，只能和同样 `ideal` 的对象并列。带真实存储路径的对象属于 `c1-ddr-typical` 一类的表。

## 8. 正确性

不做 difftest。对象自己的测试负责功能正确性；框架只保证：

- 负载能在对象上跑完并给出退出码；
- 打点窗口被对象回答；
- 同一对象、同一参数两次运行的 timer 聚合量一致。

程序跑飞时 timer 可能没有读数，`bench collect` 会得到 `steps = 0`，结果作废而不是填零。
