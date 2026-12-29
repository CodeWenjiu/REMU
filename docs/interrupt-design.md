# remu 中断实现：调研与决策清单

状态：**P1 与 difftest 注入已实施**（P3/P4 未开始）。
日期：2026-11-20。
范围：`remu_state` + `remu_simulator` + `remu_harness`。

## 0. 目标与边界

**目标**：给 remu 后端加中断投递（MSIP / MTIP 起步），支撑
`remu_app/bins/rcore/README.md:149` 的 ch3「timer-driven preemption」。

**边界**：

- 只作用于 **remu 后端**。cosim 平台的 CLINT 由 RTL 回答（见 nzea 需求 R7），
  remu 侧的 clint 设备在那条路径上已被 `externally_implemented_devices` 剔除。
- **不改 `mtime` 的时间源**（决策 D0）：保持 `Instant::now()`，主机时间。
- 不涉及多 hart、PMP、AIA、虚拟化。

## 1. 现状盘点

| 项目 | 现状 | 位置 |
|---|---|---|
| 中断 cause | 已有 MSI / MTI / MEI 三个 `Mcause` 变体 | `remu_isa/src/isa/reg/csr/mod.rs:27` |
| `mip` / `mie` / `mstatus.MIE` | 有，可读写 | `remu_state/src/reg/riscv/csr.rs:272,304` |
| 中断产生 | **无**。`mtimecmp` / `msip` 只是存储，不产生 pending | `remu_state/src/bus/device/clint.rs:81,97` |
| `mtime` | 主机时间派生，只读 | `clint.rs:46` |
| 检查时机 | **无** | — |
| 陷阱入口 | 只有 direct mode、只进 M | `opcode/UNKNOWN.rs:20` |
| 优先级 | 无 | — |
| `Mideleg` / `Medeleg` | 枚举里有，`Csr::read/write` 落到 `_ => 0` / `_ => {}` | `csr.rs:288,324` |
| `wfi` | 未实现（会当非法指令） | — |
| 批次 | harness 每批 4096 条；`run_batch` 把 PC 存在寄存器里 | `remu_harness/src/lib.rs:150` |

结论：缺的不是陷阱入口，而是**「pending 位怎么被置起来」**和**「什么时候检查」**。

## 2. spike 参考实现

| 概念 | 实现 | 位置 |
|---|---|---|
| 采样间隔 | `INTERLEAVE = 5000` 条指令 | `spike/riscv/sim.h:77` |
| 时间换算 | `INSNS_PER_RTC_TICK = 100`，每 interleave 推进 `50` tick | `sim.h:78`, `sim.cc:378` |
| 时间源可切换 | `real_time_clint` 默认 `false`；打开后 `mtime = host` | `cfg.h:93`, `cfg.cc:47` |
| pending 产生 | `clint_t::tick` 直接 backdoor 写 `mip.MTIP` | `clint.cc:102` |
| 采样触发 | CLINT 每次 load/store 前 `tick(0)`，写入后立刻重算 | `clint.cc:40,98` |
| 检查时机 | 每条指令执行前 `take_pending_interrupt()` | `execute.cc:244` |
| 使能判定 | M：`prv < M \|\| (prv == M && mstatus.MIE)`；再看 `mideleg` | `processor.cc:314` |
| 优先级 | MEI > MSI > MTI > SEI > SSI > STI | `processor.cc:258` |
| cause 编码 | `(1 << (xlen-1)) \| irq` | `processor.cc:335` |
| 陷阱不计 retired | `catch(trap_t&) { take_trap(...); n = instret; }` | `execute.cc:315` |

要点：**`real_time_clint` 开关只换时间源，中断投递逻辑一行不动**。时间源和
中断是正交的两件事。

## 3. 采样

### 3.1 采样是什么

`mtime` 是主机时钟的纯函数，`mtime >= mtimecmp` 在任何时刻都能算出来。
但**没有任何东西会在跨越的那一刻通知模拟器**，所以只能主动去问。

「采样」= 在固定的指令间隔上读一次时钟，把「现在是否已经越过 `mtimecmp`」
锁存下来。它和「程序读 `mtime`」无关：程序通过 MMIO 读到的永远是现读现值。

采样间隔 N 决定的是**中断最多晚多少条指令被发现**，不是计时精度。

### 3.2 实测数据（决定 A1）

负载：`microbench huge` + `{ step 500000000 }`，release 构建，5 次取最小值。

| 指标 | 数值 |
|---|---|
| 执行速度 | 500M 条 / 0.992 s ≈ **5.0 亿条/秒**（1.98 ns/条） |
| `Instant::now()` | **17 ns** |
| `BATCH = 4096` | 0.992 s |
| `BATCH = 64` | 1.014 s（纯批切分开销 ≈ +2%） |

一次时钟读取 ≈ **8.6 条指令的时间**，所以采样开销 ≈ `8.6 / N`：

| N | 采样开销 | 批切分 | 总开销 | 中断延迟 |
|---|---|---|---|---|
| 4096 | 0.21% | ~0.03% | ~0.24% | 8.1 µs |
| **1024** | 0.84% | ~0.1% | **~0.95%** | **2.0 µs** |
| 512 | 1.7% | ~0.3% | ~2.0% | 1.0 µs |
| 256 | 3.4% | ~0.5% | ~3.9% | 0.51 µs |
| 64 | 13% | ~2.2% | ~15% | 0.13 µs |

对照：Cortex-M 的 12 周期在 100 MHz 上约 120 ns，折算成 remu 的速度约
**60 条指令**。要「像硬件」得取 64，但那是 15% 的代价。

### 3.3 零成本能做到哪一步

| 想要 | 能否 |
|---|---|
| 循环体新增指令 = 0 | ✅ 采样点放在批边界 |
| 事件本身零成本，只在触发时付 | ✅ 仅对**空间上可预测**的事件（断点、MMIO） |
| 零成本 **且** 零延迟 | ❌ 主机时间下互斥 |

断点能免费，是因为事件绑在**地址**上，可以把指令换成 `ebreak` 让程序自己撞上。
定时器绑在**时间**上，指令流里没有任何东西知道时间，只能周期性去看。

## 4. 关键约束（动手前必须读）

### 4.1 `mip` 是逐条对比的 CSR

`Mip` 在 `CSRS_FOR_DIFFTEST_BASE` 里（`remu_isa/src/isa/reg/csr/mod.rs:192`），
`diff_mask()` 是 `0xFFFF_FFFF`（同文件 `:159`），`regs_diff` 每步都比。

### 4.2 ref 侧没有 CLINT

`spike_difftest_step` 直接调裸 `processor_t::step(1)`
（`remu_simulator/simulators/spike/src/wrapper.cc:216`），没有 `sim_t`、没有设备，
所以 ref 的 `mip` 永远是 0；`sync_regs_to_spike` 也只写 `pc` / `gpr`
（`wrapper.cc:78`），不写 CSR。

**推论**：DUT 一旦拉起 MTIP，哪怕 `mie = 0`、根本没取中断，下一条指令的
`regs_diff` 就会报 `mip` 不一致。P1 并不是「不影响现有行为」的改动。

### 4.3 主机时间下的 `mtime` 不可写

`write_64(MTIME_OFF)` 现在被忽略。若允许写，下一次采样会覆盖掉写入值，
除非改成 `mtime = host_ticks + offset` 的偏移模型。

### 4.4 非确定性是语义的一部分

主机时间下，任何读 `mtime` 的程序本身不可复现。这不是缺陷；要可复现就用
指令数时间源，或让 RTL 回答（nzea R7）。bench 的「两次运行逐字节一致」契约
落在 nzea RTL 路径上，不在这条线。

## 5. 建议的机制

### 5.1 分层

| 层 | 职责 | 位置 |
|---|---|---|
| 设备 | 声明自己有没有中断线，被问时回答是否为高 | `DeviceKind::irq_lines` / `DeviceAccess::irq_pending` |
| 时序 | 什么时候采样 | 模拟器（批边界） |
| CPU | pending / 使能 / 优先级 / 陷阱进入 | `State`（唯一入口） |

### 5.2 统一的 CPU 侧接口

所有中断相关的判断和状态迁移集中到 `remu_state/src/irq.rs`，对外只暴露一个
入口，模拟器不需要知道使能规则、优先级、委派：

```rust
// remu_state/src/irq.rs
//! CPU 侧全部中断逻辑的唯一入口。

/// 设备拉起的 mip 位。与软件可写的 `csr.mip` 分开存放，
/// 这样 `csrw mip` 不会冲掉设备位。
#[derive(Default)]
pub(crate) struct IrqLines {
    device: u32,
}

impl<P: StatePolicy> State<P> {
    /// 采样点写入设备线的当前快照。
    pub fn irq_sample(&mut self, device_bits: u32);

    /// 当前可见的待处理位（软件位 | 设备位）。
    pub fn irq_pending(&self) -> u32;

    /// 设备线的快照，difftest 注入 ref 时用。
    pub fn irq_device_bits(&self) -> u32;

    /// 在指令边界调用：可投递则完成陷阱进入并返回目标 PC，否则返回 None。
    /// 这是唯一的投递入口。
    pub fn take_pending_irq(&mut self, pc: Xlen) -> Option<Xlen>;
}
```

内部拆成三个纯函数，便于单测：

```rust
fn irq_enabled_mask(csr: &Csr) -> u32;          // priv / MIE / SIE / mideleg
fn irq_select(mask: u32) -> Option<u32>;        // 固定优先级
fn irq_enter(csr: &mut Csr, pc: Xlen, irq: u32) -> Xlen;  // mepc/mcause/... 或 sepc/scause
```

设备侧只加一个查询方法，不参与 CPU 逻辑；**设备不持有「现在」**：

```rust
// remu_state/src/bus/device/mod.rs
pub trait DeviceAccess {
    /// 被调用时计算「我这条线是否为高」；依赖时钟的设备在这里读时钟，
    /// 不自己维护时间状态。
    fn irq_pending(&self) -> u32 { 0 }
}
```

主机时间下 CLINT 的实现就是一句比较：`mtime_now() >= mtimecmp`。
采样节奏完全由 CPU 决定，设备不感知。

**并非所有设备都是中断源。** `DeviceKind::irq_lines()` 是权威声明（目前只有
CLINT 返回 `MSIP | MTIP`，其余为 0）；`Bus::new` 在构造时收集非零的索引，
`Bus::irq_pending()` 只遍历这几项，并且把返回值与声明掩码相与，防止设备报出
不属于它的位。新增一个中断源 = 改一次 `irq_lines` + 实现 `irq_pending`。

### 5.3 调用点（已实施）

```rust
// SimulatorRemu::poll_irq —— 采样与投递的唯一入口
fn poll_irq(&mut self) {
    if IS_DUT {
        let bits = self.state.bus.irq_pending();
        self.state.irq_sample(bits);
    }
    let pc = *self.state.reg.pc;
    if let Some(target) = self.state.take_pending_irq(pc) {
        *self.state.reg.pc = target;
    }
}

// run_batch：循环体不变，循环之后采样
while i < max { pc = self.step_once_at::<TRACE>(pc, data_ptr)?; i += 1; }
*self.state.reg.pc = pc;
self.poll_irq();

// step_once（difftest 路径）：先采样取陷阱，再执行一条
self.poll_irq();
let pc = *self.state.reg.pc;
...
```

`IS_DUT` 是编译期常量，ref 侧不采样自己的总线（它本来也没有设备），只用注入的
`device_irq`。

## 6. 决策清单

🔴 = 阻塞 P1，🟡 = 可后置。

### D0 时间源（已定）

保持 `Instant::now()` 主机时间。理由见 §3：采样与时间源正交，spike 亦如此。

### A. 采样

| ID | 决策 | 选项 | 结论 |
|---|---|---|---|
| A1 🔴 | 采样间隔 N | 每条 / 256 / 1024 / 4096 | **1024**（实测见 §3.2），采样点即 harness 批边界，不另设计数器 |
| A2 🔴 | 采样发起方 | (a) `Bus::irq_pending` 轮询设备；(b) 模拟器直接问 `Clint` | **(a)**，新增中断源只需实现 `irq_pending`；设备不持有时间状态 |
| A3 🔴 | `mtimecmp` 复位值 | `0`（spike 语义）/ `u64::MAX` | **`u64::MAX`**，否则复位即 pending，见 §4.1 |
| A4 🔴 | `msip` 位宽 | 整字 / 仅 bit 0 | **仅 bit 0**（spec WARL） |
| A5 🟡 | `mtime` 可写性 | 只读 / 偏移模型 | **只读**，注释说明原因 |
| A6 🟡 | 采样间隔是否做成 option | 硬编码 / `--sim-opt` | **先硬编码** |

### B. pending 表示

| ID | 决策 | 选项 | 结论 |
|---|---|---|---|
| B1 🔴 | 设备 pending 位放哪 | (a) OR 进 `csr.mip`；(b) 独立 `device`，读时合并 | **(b)**，见 §5.2 的 `IrqLines` |
| B2 🔴 | `csrw mip` 可写位 | 整字 / 仅 SSIP | **仅 SSIP**；MTIP/MSIP/MEIP 在 `mip` 里只读 |
| B3 🟡 | `sip`/`sie` 视图 | 固定 `0x222` / 按 `mideleg` | P1 不动，D3 时一起改 |
| B4 🔴 | 写 `mtimecmp`/`msip` 后 | 立刻重算 / 下次采样 | **立刻**更新设备线的快照；真正投递仍在下个边界 |

### C. 检查时机

| ID | 决策 | 结论 |
|---|---|---|
| C1 🔴 | 检查粒度 | **批边界**（A1 = 1024）。循环体零新增；`mepc` = 边界上那条指令 |
| C2 🔴 | 每指令缓存 | **不需要**（批边界采样后直接判断）。若将来改每指令再引入 |
| C3 🔴 | 取中断那步计 retired 吗 | **不计**（spike `execute.cc:315`）。需要 `run_batch` 回报实际条数 |
| C4 🔴 | `mstatus.MIE` 门控 | **按 spec**：`prv < M` 时无视 MIE，仅 `prv == M` 看 MIE |

### D. 投递范围

| ID | 决策 | 结论 |
|---|---|---|
| D1 🔴 | `mtvec` vectored | **支持**（`base + 4 * cause`） |
| D2 🟡 | 优先级表 | P1 只做 **MEI > MSI > MTI** |
| D3 🟡 | 本轮做 `mideleg` + S 投递 | **后置**。不做则 M 模式固件接 MTIP 再转 `mip.SSIP` |
| D4 🟡 | `Mcause` 补 S 级三码 | 随 D3 |
| D5 🟡 | `wfi` | **后置**，但 D3 之后空闲循环会需要它 |

### E. difftest

| ID | 决策 | 结论 |
|---|---|---|
| E1 🔴 | 冲突已知（§4.1/4.2） | — |
| E2 🔴 | 注入通道 | **新增窄接口 `SimulatorCore::sync_irq(bits)`**，与 `sync_regs_from` 并列；**不复用整块同步** |
| E3 🔴 | 注入时机 | 每步、`ref.step_once()` 之前；仅在位图变化时调用 |
| E4 🔴 | difftest 下的采样粒度 | **1**（DUT 逐条采样）；理由见 §7.4 |

### F. 其它

| ID | 决策 | 结论 |
|---|---|---|
| F1 🟡 | `stat_irq_taken` / trace 伪指令 | 调试有用，不属功能 |
| F2 🟡 | cosim 平台范围 | 不改；CLINT 由 RTL 回答 |
| F3 🟡 | 测试形态 | CSR 单测 + M 模式固件 + difftest 用例 |

## 7. 已知风险与待处理项

以下不是新决策，而是实施时必然会撞到、现在就应该知道的点。

**7.1 `step N` 的计数（已解决）。**
实现把陷阱放在批循环**之后**：批内仍恰好 retired `max` 条，陷阱本身不占步数，
`steps += to_run` 保持正确，**不需要改 trait 签名**。difftest 路径同理 ——
`step_once` 先取陷阱再执行一条，一次调用仍 retired 一条。

**7.2 断点与中断撞在同一边界。**
中断在取指**之前**判断，所以先取中断；断点补丁的 `ebreak` 要等 `mret`
回来才执行。spike 也是这个顺序，需要在测试里确认。

**7.3 `csrw mie/mip/mstatus` 在批中间生效。**
写入不会立刻触发投递，最晚等到下个边界（≤1024 条）。这符合「离散发现」的模型，
但和「写 `mtimecmp` 立即重算 pending」是两件事，不要混。

**7.4 difftest 下的 DUT / REF 分工（已实施）。**

统一模型：**中断是外部输入，DUT 决定「哪个指令边界、哪些 pending 位」，REF
只接收同样的输入，然后自己走自己的陷阱流程。** 三方都遵守。

| 角色 | 设备 | 采样周期 | 注入通道 |
|---|---|---|---|
| remu DUT | 有 | 1024（普通）/ **1（difftest）** | —— |
| remu REF | 无 | —— | `State::irq_sample()`（普通方法） |
| spike REF | 无 | —— | 新增 FFI `spike_difftest_set_mip()` |

harness 的步进顺序：

```rust
self.dut_model.step_once::<TRACE>()?;      // DUT: sample → take → execute
let bits = self.dut_model.state().irq_device_bits();
self.ref_model.sync_irq(bits);             // 无条件调用；去重在 ref 内部
// MMIO 事件则整块同步并跳过 ref 一步
self.ref_model.step_once::<0>()?;          // ref 自己的 take_pending_irq
```

去重放在实现侧：remu-ref 是一次字段赋值，不需要判断；spike-ref 自己记
`last_irq`，相同值直接返回，避免一次 FFI 调用。harness 不知道这个代价差异。

**E4 为什么不能「注入一步就清」**：`Mip` 的 `diff_mask` 是 `0xFFFF_FFFF`，
每步都比；DUT 的 `csrr mip` 返回 `csr.mip | device` 且 `device` 持续存在。
ref 一旦清掉，`mip` 这一项就立刻对不上。所以 ref 的 `mip` 必须持续可见，
DUT 的检查节奏也只能跟着变成逐条。

**为什么不复用 `sync_regs_from` 整块同步**：它只搬 `pc`/`gpr`，不搬 CSR，
要用于中断就得扩 ABI（至少 8 个 32 位 CSR）；更重要的是，整块拷贝等于放弃
对陷阱逻辑的验证。窄接口下 REF 仍然独立决定：门控、优先级、cause 编码、
`mepc`/`mstatus` 迁移、委派。**这正是本次新增的全部逻辑。**

**`--difftest remu` 的价值**：两边是同一份代码，逻辑 bug 抓不到，它验证的是
「重放确定性」（采样快照与注入时序一致）。真正交叉验证中断逻辑的是
`--difftest spike`。

**附带发现**：`mideleg`/`medeleg` 现在 remu 读 0、写丢弃，而 spike 是遵循的。
任何写这两个 CSR 的测试**现在就会分叉**。这不是中断引入的，但 P3 应该一并修。

**7.5 `mtvec` 的保留模式。**
`mtvec[1:0]` 为 2/3 时是保留值。需要决定是断言、当成 direct，还是忽略低两位。
spike 走 `tvec & ~3`，我们目前也是 `mtvec_base()`，建议保持一致。

**7.6 `Mideleg` 未实现 ⇒ S 模式中断不可用。**
P1 只服务 M 模式。rcore ch3 需要 D3。

**7.7 `wfi` 缺失。**
空闲循环会当非法指令。P3 之后如果内核用 `wfi` 等中断，必须先补上，否则会死循环
在非法指令陷阱里。

**7.8 性能需要在真实实现后复测。**
§3.2 只测了批切分本身。加上每批一次 `bus.irq_pending()` 遍历设备（约 10 个）后，
每批多一次遍历；
如果设备变多，建议在 `Bus` 里缓存定时器设备下标。

**7.9 `mip` 的可见性。**
`csrr mip` 必须能读到设备位（B1 的读时合并）。否则内核看不出中断源。

## 8. 落地顺序

| 阶段 | 内容 | 依赖 |
|---|---|---|
| **P1** | A1–A4 + B1/B2/B4 + C1–C4 + D1/D2 + §5 的接口 | 无（但会让 difftest 失败，见 E2） |
| **P2** | E2/E3（+ E4）：`spike_difftest_set_mip` | P1 |
| **P3** | D3/D4/B3：`mideleg` + `stvec` 投递 + `sip`/`sie` 视图 | P2 |
| **P4** | D5：`wfi` | P3 |

**注意**：P1 与 P2 必须一起落地，否则 difftest 用例会在 `mip` 上分叉。

## 9. 参考索引

- `remu_state/src/bus/device/clint.rs` —— CLINT 设备（当前仅计时）
- `remu_state/src/bus/device/mod.rs` —— `DeviceAccess` / `DeviceKind`
- `remu_state/src/bus/mod.rs:60` —— `Bus`（`device: Box<[(DeviceConfig, Box<dyn DeviceAccess>)]>`）
- `remu_state/src/reg/riscv/csr.rs` —— CSR 读写、`mstatus` 位操作、trap 进出
- `remu_simulator/simulators/remu/src/riscv/opcode/UNKNOWN.rs` —— `trap` / `trap_s`
- `remu_simulator/simulators/remu/src/riscv/opcode/SYSTEM.rs` —— `ecall` / `mret` / `sret` / CSR 指令
- `remu_simulator/simulators/remu/src/simulator_trait.rs:187,199` —— `step_once` / `run_batch`
- `remu_harness/src/lib.rs:150,165` —— 批大小与 difftest 步进
- `remu_simulator/simulators/spike/src/wrapper.cc:78,216` —— ref 侧寄存器同步与 `step(1)`
- spike 源码：`remu_simulator/simulators/spike/spike/riscv/{clint.cc,processor.cc,execute.cc,sim.cc,cfg.cc}`

## 10. 实施记录（P1）

| 文件 | 改动 |
|---|---|
| `remu_isa/src/isa/reg/csr/mod.rs` | `irq` 位常量与 `irq_cause` |
| `remu_state/src/irq.rs`（新） | 单一入口：门控 / 优先级 / 陷阱进入 |
| `remu_state/src/reg/riscv/csr.rs` | `device_irq` 字段；`mip` 读时合并、写仅 SSIP |
| `remu_state/src/bus/device/{mod,clint}.rs` | `DeviceKind::irq_lines` + `DeviceAccess::irq_pending`；CLINT 按需计算、`mtimecmp` 复位 `u64::MAX`、`msip` 仅 bit0、RV32 分段写比较器 |
| `remu_state/src/bus/mod.rs` | `Bus::irq_pending`（只问声明了中断线的设备） |
| `remu_simulator/src/simulator_trait.rs` | `SimulatorCore::sync_irq`（默认空） |
| `remu_simulator/simulators/remu/src/simulator_trait.rs` | `poll_irq`；`step_once` / `run_batch` 调用点；`sync_irq` 实现 |
| `remu_harness/src/lib.rs` | `BATCH = 1024`；ref 步进前注入 |
| `remu_simulator/simulators/spike/src/{wrapper.cc,difftest_abi.h,ffi.rs,simulator.rs}` | `spike_difftest_set_mip` + `sync_irq` 实现 |

验证：

- 单元：CLINT 拉起 MTIP/MSIP、RV32 两次写比较器、`mip` 读时合并与只读位、
  MIE 门控、优先级、vectored `mtvec`、陷阱入口的 `mepc`/`mcause`/`mstatus`。
- 集成：CLINT → bus → `take_pending_irq`；`run_batch` 在批尾取陷阱，
  `step_once` 在指令前取陷阱（`mepc` = 未执行的那条）。
- 回归：`microbench huge` 5 亿条，`--difftest remu` / `--difftest spike` 均无失配；
  吞吐 0.96 s（改造前 0.99 s），无回归。
