# remu 侧需求：普通 dump 对象

日期：2026-11-12
状态：待 remu 侧完成
配套：`crates/bench/README.md`；`crates/bench/nzea-requirements.md`

## 0. 背景

nzea 侧已删除 bench top 与 `--target bench`。基准对象就是普通 `--target core` / `--target tile`
dump：

- core 顶层的总线替身固定一拍回答，不带平台存储延迟；
- tile 自带存储/设备路径，延迟由 `PlatformDevices` 推导；
- 统计名使用根 scope：`stat_core_*`、`stat_bench_timer_*`、`stat_icache_*` 等。

没有 `--statsScope`、`--memoryLatency`、`bench-tile` / `bench-core`。

remu 侧已有未提交的 simulator 改动；本文件只列 nzea 侧已定的接口和验收。

## 1. 需求

### R1 对象选择

- `--sim-opt target=core|tile` 加载 `NzeaCore` / `NzeaTile`；默认 `core`。
- 不加 `statsScope` / `memoryLatency` 一类的参数。
- 验收：core / tile 都能启动并运行到 `stat print`。

### R2 dump 参数

- `core` 接受 `lsqDepth`、`clockHz`。
- `tile` 接受 `lsqDepth`、`clockHz`、`icache`、`dcache`。
- 参数集进入模型缓存 key；改变任一参数重建 `.so`。

### R3 时钟与复位

- 按 `clockHz` 驱动 `clock`；core / tile 缺省 50 MHz。
- `clockHz` 的 dump 参数与实际驱动频率一致：UART、I2C、CLINT 的时序由它推导。
- 复位至少保持 16 拍，同步释放。

### R4 ELF

- ELF 加载到 `0x8000_0000`；同一个 ELF 在 core / tile / tile-无 cache 上都能跑。

### R5 BenchTimer

- `0x0020_0000`–`0x0020_001F` 由 DUT 回答，仿真器不得拦截。
- 聚合量是普通 `stat_*_bench_timer_{steps,last,max,min,sum}`。
- **当前状态：** `robot_arm` 还没有 `bench_start` / `bench_end`（回滚后的版本），所以 timer
  聚合量为 0。remu 侧需要把这两条 MMIO 写加回 app，timer 才会工作。

### R6 统计输出

- `stat print` 输出所有 scope；设计侧名字是根 scope（`stat_core_*`、`stat_bench_timer_*` 等）。
- platform 组输出 `clock_hz` 与 `bench_cycle`（仿真器自己的 `cycle_count`，与对象同一时钟、
  同一起点）。
- RTL 不再生成 `stat_bench_cycle`。

### R7 `mtime` 是 RTL 时间

- CLINT 窗口 `0x0200_0000`–`0x0200_BFFF` 由 DUT 的 RTL CLINT 回答，仿真器不再回答。
- `mtime` 每 `clockHz / 10 MHz` 拍加一（50 MHz 下 5 拍）；桥接流 `timeResetN` 接 1，
  load 不清零，纪元是仿真时间 0。
- 仿真器不得用主机时间回答 `mtime`。

### R8 difftest 的 `mtime`

- `commit_trace` 保持 7 参数，不带数据访问地址；N3 已撤销。
- 本轮读 `mtime` 的负载使用 `difftest: none`。
- 具体同步机制以后再定，不要依赖 commit trace 扩展。

### R9 不做的事

- 不做 HostTime。
- 不做定时器中断。
- 不恢复 bench target / bench top。

### R10 确定性

- 主机时间不得进入被测对象读到的任何设备。
- 同一 ELF、同一参数、同一模型，两次运行的 timer 聚合量逐字节相同。

### R11 批处理

- `--batch --startup "{ step N } and { stat print }"` 对 core / tile 可用。

## 2. 接口汇总

### sim-opt

| key | 适用 target | 含义 |
|---|---|---|
| `target` | 全部 | `core` / `tile` |
| `icache` | `tile` | cache 几何，或 `none` |
| `dcache` | `tile` | cache 几何，或 `none` |
| `lsqDepth` | `core` / `tile` | 队列深度 |
| `clockHz` | `core` / `tile` | 对象时钟 |
| `watchdog` | 全部 | 主机存活判断 |

### MMIO

| 窗口 | 基址 | 大小 | 谁回答 |
|---|---|---|---|
| BenchTimer | `0x0020_0000` | `0x20` | DUT RTL |
| CLINT | `0x0200_0000` | `0xC000` | DUT RTL |

### stat 命名

- `bench_cycle`：仿真器报告的对象时钟拍数。
- `stat_bench_timer_{steps,last,max,min,sum}`：timer。
- `stat_bench_timer_bucket_NN`：每步区间的 32 桶对数直方图。
- `stat_core_*`：core 的计数器。
- `stat_icache_*` / `stat_dcache_*` / `stat_arm_*` 等：tile 的设备计数器。

## 3. 验收

```sh
# core
nix develop ../remu --command bash -c 'cd ../remu && just run-app robot_arm riscv32i --platform remu -- --platform nzea --sim-opt target=core --sim-opt watchdog=3x30 --batch --difftest remu --startup "{ step 100000 } and { stat print }"'

# tile
nix develop ../remu --command bash -c 'cd ../remu && just run-app robot_arm riscv32i --platform remu -- --platform nzea --sim-opt target=tile --sim-opt watchdog=3x30 --batch --difftest remu --startup "{ step 100000 } and { stat print }"'

# tile，无 cache
nix develop ../remu --command bash -c 'cd ../remu && just run-app robot_arm riscv32i --platform remu -- --platform nzea --sim-opt target=tile --sim-opt icache=none --sim-opt dcache=none --sim-opt watchdog=3x30 --batch --difftest remu --startup "{ step 100000 } and { stat print }"'
```

期望：

- `stat_core_*` / `stat_bench_timer_*`（core），`stat_core_*` / `stat_bench_timer_*` /
  `stat_icache_*`（tile）；
- platform 组有 `clock_hz` 与 `bench_cycle`；
- `bench_cycle` 等于设计内的 cycle 计数器；
- 同参数两次运行的 timer 聚合量逐字节一致。

## 4. 回滚

- 全部是 sim-opt 参数；删除它们即恢复默认 core / tile 行为。
- `bench_cycle` 是仿真器输出，不进入 RTL；`commit_trace` 保持 7 参数。
