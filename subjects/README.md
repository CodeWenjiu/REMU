# 外部对象（subject）契约 v0.1

本文定义外部 RTL 如何接进测量框架。一个 subject 是一个现成的设计加上一层薄壳，满足同一组边界条件后，用同一份负载、同一个 `BenchTimer`、同一套结果格式参与横向比较。

状态：草案。框架侧的 `subject` 校验入口和 remu 的 `rtl` 后端尚未实现，本文先固定目录和字段。

## 1. 与 core / tile 的区别

`core`、`tile`、`fpga` 是 nzea 自己生成 RTL 的层级（zaozi → MLIR → firtool）。`subject` 不生成 RTL：设计来自外部仓库，nzea 只校验边界并整理成 remu 能加载的目录。

因此 `subject` 不继承 `NzeaCoreParameter` 或 `NzeaTileParameter` 的字段。它自己的字段只有顶层、时钟、存储模型和统计 schema。

## 2. 目录

```
subjects/
  <name>/
    subject.toml
    filelist.f
    shim.sv
    <Top>.stats.toml
```

`_template/` 是字段和文件形状的模板，不是可运行的对象。

| 文件 | 职责 |
|------|------|
| `subject.toml` | 对象的元数据：顶层、时钟、存储模型、schema 路径 |
| `filelist.f` | RTL 源文件，一行一个，顺序即编译顺序；相对本目录 |
| `shim.sv` | 边界适配：外部核的原生接口 → LiteBus，并实例化 `BenchTimer` |
| `<Top>.stats.toml` | 统计声明（schema v2），`design` 必须等于 `top` |

## 3. `subject.toml`

```toml
schema = "nzea-subject/1"
name = "ibex"
top = "IbexSubject"
filelist = "filelist.f"
stats = "IbexSubject.stats.toml"
clock_hz = 50000000
memory_latency_ns = 230
difftest = "none"
notes = ""
```

| 字段 | 类型 | 含义 |
|------|------|------|
| `schema` | string | 契约版本，当前固定 `nzea-subject/1` |
| `name` | string | 结果里的对象名，同一张表内唯一 |
| `top` | string | Verilator 顶层模块名 |
| `filelist` | string | 相对路径，缺省 `filelist.f` |
| `stats` | string | 相对路径，必须存在；`design` 字段等于 `top` |
| `clock_hz` | integer | 驱动时钟；结果里的 `platform.clock_hz` |
| `memory_latency_ns` | integer，可省略 | 存储路径的绝对延迟声明；省略表示未知，结果里为 `null` |
| `difftest` | string | 外部对象固定 `"none"` |
| `notes` | string，可省略 | 自由文本，写进结果 |

`memory_latency_ns` 省略时，这个对象只能和同样省略的对象比较；声明了就要和 RTL 的实际路径一致，不能拿一个数去凑另一张表。

## 4. 边界

`shim.sv` 的顶层端口就是对象边界，和 `nzea_bench/README.md` 第 2 节一致：

| 端口组 | 方向 | 形状 |
|--------|------|------|
| `clock` | 输入 | 一根时钟 |
| `resetN` | 输入 | 低有效，同步释放 |
| `ibus_*` | 主 | LiteBusRO：addr、user、id；响应 data、user、id |
| `dbus_*` | 主 | LiteBusRW：addr、wdata、wen、wstrb、user、id；响应 data、user、id |

不要求 `commit_msg`：外部对象不参与 difftest。

shim 自己完成三件事：

1. 把外部核的取指和访存接到上面的 LiteBus 端口；
2. 实例化 `BenchTimer`（`nzea_device` 生成的 `BenchTimer.sv`，窗口 `0x0020_0000`）；
3. 把 `BenchTimer` 的窗口从核的 dbus 上分流，其余地址交给外部总线。

`BenchTimer` 属于对象，不属于 harness。核内部不要观察 START/STOP；marker 只是两次普通存储。

## 5. 统计

`<Top>.stats.toml` 使用 nzea 的 schema v2。最低要求是 `BenchTimer` 的 37 个计数器：

- `stat_bench_timer_steps`、`_last`、`_max`、`_min`、`_sum`；
- `stat_bench_timer_bucket_00` 到 `_31`。

其余计数器可选；加了就按 region 分组显示，不加不影响结果格式。

格式见 `_template/TemplateSubject.stats.toml`。要点：

- `schema = 2`；
- `design` 等于 `top`；
- 每个 counter 的 `source` 是声明它的模块名（小写标识符），`region` 是显示分组；
- `width` 不超过 64。

## 6. 校验（待实现）

`just subject <name> --outDir <dir>` 将检查：

1. `subject.toml` 能解析，`schema` 是 `nzea-subject/1`；
2. `filelist.f` 里的文件都存在，`top` 在其中定义；
3. 顶层端口覆盖第 4 节的四组；
4. `stats` 文件存在，`design == top`，37 个 `bench_timer` 计数器齐全且宽度合法；
5. `difftest` 是 `"none"`。

通过后把目录原样交给 remu：

```sh
remu_cli --platform rtl --sim-opt subject=subjects/ibex --elf app.elf ...
```

`--platform rtl` 是待实现的模型提供者：它复用 nzea 后端的 Verilator 构建、DPI 和 `stat` 读取，只把 `just dump` 换成读 subject 目录。

## 7. 可比性

一个 subject 的结果和 `core` / `tile` 同表，需要：

- 同一 `workload.elf_sha256` 与 `isa`；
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
