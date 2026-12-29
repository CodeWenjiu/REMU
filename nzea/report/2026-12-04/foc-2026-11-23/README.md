# ODrive FOC 电流环 · RV32IM 实测（2026-11-23）

## 目的

在 core 目标上跑一个真实的 FOC 电流环，量一次迭代的拍数，和 20 kHz 电流环的预算对照，
为"关节层值不值得下放我们的设计"提供第一组数据。

## 来源

算法移植自 ODrive 的 `Firmware/MotorControl/foc.cpp` 和 `utils.cpp`，
commit `3a2e4dd1bfbda9e4c534d5c7d8428a99c361e783`：

- Clarke 变换、Park 变换、d/q 电流 PI、调制饱和与积分抗饱和；
- 逆 Park、SVM（六扇区，`utils.cpp` 的原始实现）；
- 输入电流的 Park 角、PWM 输出角的相位补偿。

移植的部分：

- `std::optional` / `InputPort` 折成普通的 `FocState` 状态结构；
- sin/cos 用 256 项表 + 线性插值（对应 CMSIS `arm_sin_f32`/`arm_cos_f32` 的形状）；
- `sqrt` 用 8 次 Newton 的软件实现（RV32IM 没有 F/D，也没有 libm）；
- 输入三相电流在计时窗口外预计算（真实系统由 ADC 提供），窗口内只跑 FOC 本体。

这个程序是 ODrive 算法的移植，不是 ODrive 固件的原样构建；数字衡量的是 RV32IM 软浮点核，
不能直接当成 ODrive 在 Cortex-M4F 上的性能。

## 构建与运行

工具链：

- 编译：未包装的 clang 21，`--target=riscv32-unknown-elf -march=rv32im -mabi=ilp32`
  （带 RVC 的 `riscv32-freestanding` 默认目标不行，核不支持 C 扩展）；
- 链接：`rust-lld` + Rust 的 `libcompiler_builtins`（`riscv32im-unknown-none-elf`，软浮点，
  提供 `__mulsf3` / `__divsf3` 等）；
- 运行：remu 的 nzea 后端，`--isa riscv32im --sim-opt target=core`。

```sh
# 在 remu 的 dev shell 里用未包装的 clang 编译
clang++ --target=riscv32-unknown-elf -march=rv32im -mabi=ilp32 -O2 \
  -ffreestanding -fno-exceptions -fno-rtti -c foc.cpp -o foc.o

# 链接；rust-lld 和 sysroot 用当前 Rust 工具链的
SYSROOT="$(rustc --print sysroot)"
rust-lld -flavor gnu -T link.ld -o foc.elf foc.o \
  "$SYSROOT"/lib/rustlib/riscv32im-unknown-none-elf/lib/libcompiler_builtins-*.rlib

# 在 remu 仓库里运行
remu_cli --elf foc.elf --isa riscv32im --platform nzea --batch \
  --startup '{' continue '}' --sim-opt target=core watchdog=10
```

## 结果

```
foc: iterations=2000 steps=1 cycles=25122090 cycles_per_iter=12561 checksum=2890785
```

- 50 MHz 下：12,561 拍/次 = 251 µs/次，单电机约 **3.98 kHz**。
- 20 kHz 的预算：50 µs = **2,500 拍**；单路差 **5 倍**。
- 一颗核控 6 路（顺序执行）：6 × 12,561 = 75,366 拍/周期，50 MHz 下约 **663 Hz**。
- 如果 6 个控制端是 6 颗核各控一路：每颗核都差 5 倍。

BenchTimer 的第一次 START/STOP 是 warmup，程序里先打了一对 warmup 再测；
`steps=1` 表示测到了一个有效窗口。两次运行的 checksum 一致。

## 口径

- 数字包含软浮点的加/乘/除、软件 sqrt 和查表 sin/cos；没有 FPU，也没有硬件 sqrt。
  定点 Q15、FPU 或专用数据通路会明显降低这个数，这是下一步要量的。
- ODrive 原版跑在 Cortex-M4F（硬件 FPU、硬件 sqrt、CMSIS 表），所以这不是和 TI C2000 的
  公平对比；它说明的是"通用 RV32IM 软浮点做这层"的成本。
- 输入电流预计算，窗口内没有 ADC 采样、没有电流环外层的速度/位置环，也没有通信；
  这些会另外增加时间。

## 对"下放到 6 这层"的判断

关节层不是没有计算，而是它的计算形态和"宽并行加速"不匹配：

1. **并行维度窄**：电流环内部只有 3 相、2 个 dq 分量；Clarke/Park 可以一拍并行，但
   串行链（采样 → Clarke → Park → PI → 逆 Park → SVPWM → PWM）是固定的。实时判据是
   单路这条链的延迟。
2. **跨轴并行存在，但不缩短单路延迟**：6 路独立，可以 6 核或 6 lane SIMD；但 12,561 拍的
   单路链在 251 µs 才出结果，6 路并行只是让六路都在 251 µs 出结果，仍然超过 50 µs 的周期。
   要满足 20 kHz，必须把单路链压到 2,500 拍以内，靠定点/FPU/专用数据通路。
3. **加速的形态是低延迟固定功能**：CORDIC、定点 MAC、硬件 Clarke/Park/SVPWM。TI 的
   C2000 用 CLA/TMU 已经把这块做到位；我们的通用核加宽并行加速器在这层没有优势。
4. **关节层还有中等算力的负载**：阻抗/导纳、重力/摩擦补偿、力/位置预处理、安全监控。
   这些是小矩阵/小向量运算，能并行，但参数依赖上层，实时预算宽（1 ms 级），
   算力需求中等。真正的大矩阵/张量运算在上层（IK、动力学、规划、学习、LLM、视觉）。
5. **C2000 是混合信号 MCU**：换核不等于换芯片，PWM/ADC/运放/驱动/保护才是难点。
   一个核团队去做关节芯片，战线会拉得很长。

还成立的"6 这层"故事只有一个：**6 合 1 的集成控制 SoC**。一颗芯片 6 轴，共享 PWM/ADC，
价值在集成、成本、跨轴同步和确定性，不在单轴 FOC 加速。和 C2000 比的是系统，不是核。

## 要和导师确认的

1. "6 个电机控制端"是 6 颗芯片，还是一颗芯片 6 核？
2. "加速"加速的是 FOC、传感器预处理，还是上层（IK/动力学/LLM/视觉）？
3. 目标主频（50 / 100 / 200 MHz）和对标 TI 型号。
4. 控制频率（20 kHz 电流环？）和"无损压缩"的对象。

结论：如果目标是"替代 TI 的电机控制芯片"，要面对混合信号外设和 C2000 生态，风险最高；
如果目标是"证明我们能做实时控制芯片"，6 合 1 集成或关节层的实时 + 预处理节点更合适；
如果目标是"真正吃算力的加速"，上层才是宽并行的用武之地。
