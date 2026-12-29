---
name: iverilog-debug
description: Step-by-step checklist for diagnosing deadlocked or failing iverilog simulations. Use when a simulation hangs, produces X values, or shows no commit progress.
---

# iverilog 仿真调试指南

## 超时 vs 死锁

在诊断失败的仿真时，始终从较短的超时（10 秒）开始，然后翻倍。**若增加超时后提交计数始终不变，先确认时间和时钟是否仍在前进，再排查停顿或死锁。** 不要继续增加超时——应调查最后几条提交。

## 数据损坏检查清单

从 remu 工作区根目录进入默认的 `nix develop` 环境。在所属包的 `tests/` 下复现问题，使用 `just test-match <package> <pattern>` 运行定向测试。`crates/nzea/test` 中的 `simulate` 负责调用 `firtool`、`iverilog` 和 `vvp`。

### 1. 提交跟踪中出现 X

`rd=xN val=0xXXXX` 或 `next_pc=0xXXXX` 表示未知值传播到了提交接口。沿输入反查复位、寄存器和内存的初始化过程。

- 程序加载时被截断，检查测试平台实际写入的地址范围和最后一个字
- BSS 段未清零（检查 `_start` 代码）
- 栈/堆溢出超出 RAM 末尾（检查 `x2` 的值与 测试平台的 RAM 范围的比较）

### 2. 卡在同一 PC

检查该 PC 处的汇编代码和循环退出条件。

- **LSR 轮询**：`lbu aN, offset(t0); andi; beqz loop`——驱动程序与硬件寄存器映射之间的 `offset` 不匹配
- **自跳转**：`j .`——加载了错误的指令，或者指令正确但预期应该跳出循环

### 3. 完全没有提交

检查时钟和复位释放顺序、复位 PC、第一次取指请求及对应的响应握手。使用 `just pulse --wave <path> info` 核对波形时间范围，再通过 `scope` 和 `signal` 确定当前设计的层级和信号名。

## Verilog 中的哨兵值

优先根据明确的长度加载镜像，核对装入的字节数。任意数据字都可能出现在镜像中，单一哨兵值可能导致截断。
