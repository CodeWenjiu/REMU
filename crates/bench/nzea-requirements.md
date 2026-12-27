# nzea 侧需求：CLINT 与 mtime

日期：2026-11-12
状态：待实现
配套：`crates/bench/README.md`；`crates/bench/remu-requirements.md`

## 0. 背景

bench top 与 `--target bench` 已删除。基准对象就是普通 `--target core` / `--target tile`
dump：core 顶层的总线替身固定一拍回答，平台存储路径只存在于 tile。

本轮只做两件 RTL 的事：

1. 桥接流里 CLINT 由 RTL 回答，而不是交给仿真器；
2. `mtime` 在对象复位（load）后不被清零。

不做：commit trace 扩展（已驳回）、HostTime、定时器中断。

## 1. N1 桥接流的 CLINT 由 RTL 回答

`NzeaCore`（core）与 `NzeaTile`（tile）在 `RtlFlow::Verilator` 下都实例化 Clint，并把 CLINT
窗口从 dbus 路由到该实例，不再经过 DPI。

- `NzeaCore` 在 BenchTimer 路由旁增加 CLINT 窗口；响应 mux 用 2 位 `pending` 区分
  BenchTimer / CLINT / 外部 DPI 总线。
- `NzeaTile` 的 CLINT 走硬件分支；fabric 的其他窗口不变。
- CLINT 的 `timer_interrupt` 在桥接流保持 tied-off，synthesis 流保持现状。

窗口/寄存器定义：

| 偏移 | 名称 | 访问 | 语义 |
|---|---|---|---|
| `0x0000` | msip | R/W | 读 0，写忽略（v1 不支持软中断） |
| `0x4000` | mtimecmp 低 32 位 | R/W | 写入更新 |
| `0x4004` | mtimecmp 高 32 位 | R/W | 写入更新 |
| `0xBFF8` | mtime 低 32 位 | R | 读取当前值 |
| `0xBFFC` | mtime 高 32 位 | R | 读取当前值 |

窗口基址 `0x0200_0000`，大小 `0xC000`。其余偏移读 0、写忽略。

验收：`Clint.sv` 不含 `bus_read` / `bus_write`；`stat_bench_timer_*` 出现；core/tile 的现有
单测通过。

## 2. N2 mtime 的复位语义

`mtime` 从平台时间起点开始为 0，之后自由运行；速率 `clockHz / timeHz` 拍一次，
`timeHz = 10 MHz`。

- `clockHz` 必须是 `timeHz` 的整数倍且不小于 `timeHz`；由 CLI 显式传入，缺省 50 MHz
  （5 拍一次）。
- 对象复位（load）不清零 mtime：`reset` 复位核与 BenchTimer，但不复位 CLINT 的时间计数。
  CLINT 的总线侧仍由 `resetN` 复位。
- 桥接流没有 `timeReset` 端口。实现把 `timeResetN` 接 `1`：mtime 的纪元是仿真时间 0，
  不是复位释放；load 不再清零。
- synthesis 流保持现有的独立 `timeReset` 端口（FPGA 的 `resetTime` 域）。

**已知偏差：** zaozi 没有“只给初值、不复位”的寄存器 API；`RegInit` 需要 `Ref[Reset]`，而普通
`Reg` 无初值会被 firtool 折成常量。若必须精确到“释放时为 0”，需要给对象加 `timeReset` 端口，
由 harness 在首次上电时拉低、之后保持高。

## 3. 接口

### CLI

| 参数 | 适用 target | 含义 |
|---|---|---|
| `--clockHz <hz>` | core / tile | 对象时钟；CLINT 由它分频 |
| `--icache` / `--dcache` | tile | cache 几何或 `none` |
| `--lsqDepth` | core / tile | load/store 队列深度 |

没有 `--statsScope`、`--memoryLatency`、`--target bench`、`--design`。

### 统计名

- core：`stat_core_*`、`stat_bench_timer_*`
- tile：`stat_core_*`、`stat_bench_timer_*`、`stat_icache_*`、`stat_arm_*` 等
- `stat_bench_timer_bucket_NN`：每步区间的 32 桶对数直方图（`NN` 为 00–31，桶内为 `[2^NN, 2^(NN+1))` 拍）
- 仿真器另外报告 `bench_cycle`（`cycle_count`），与对象同一时钟、同一起点。

## 4. 验收

```sh
just dump --target core --isa riscv32i --flow yosys
just dump --target core --isa riscv32i
just dump --target tile --isa riscv32i
just dump --target tile --isa riscv32i --icache none --dcache none
```

检查：

- `--target bench` / `--design` / `--statsScope` / `--memoryLatency` 都不存在；
- `Debugger.sv` 的 `commit_trace` 是 7 参数；
- `Clint.sv` 无 `bus_read` / `bus_write`；
- 统计名与第 3 节一致；
- 单测：`nzea_top.test`、`nzea_tile.test`、`nzea_device.test`、`nzea_core.test`；
- `nzea_fpga.compile` 通过。

## 5. 回滚

恢复桥接流 CLINT 走 `HasDpiBus`、`timeResetN` 接回 `resetN`；commit trace 保持 7 参数。
