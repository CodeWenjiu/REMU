# Ibex

lowRISC Ibex 作为基准对象。配置是 RV32IMC、两级流水、无分支预测、无 cache、FF 寄存器堆，`ibex_top` 原样使用（含它的时钟门控）。

外部仓库不入库：

```nu
git clone --depth 1 https://github.com/lowRISC/ibex subjects/ibex/ibex
git -C subjects/ibex/ibex fetch --depth 1 origin 3d524f19ee8e464b3fb0e29c77dc9ff45934815a
git -C subjects/ibex/ibex checkout 3d524f19ee8e464b3fb0e29c77dc9ff45934815a
```

`filelist.f` 列的源文件分两类：`rtl/ibex_*` 是核本身，`vendor/lowrisc_ip` 下是它实例化的 prim，以及编译期要 `include` 的宏文件（`.svh` 只复制，不单独编译）。

复位 PC 是 `boot_addr_i + 0x80`：`boot_addr_i` 给 `0x8000_0000`，核从 `0x8000_0080` 起跑。shim 把复位后第一次对 `0x8000_0080` 的取指换成 `j 0x8000_0000`（`0xF81FF06F`），因此链接在平台入口 `0x8000_0000` 的负载原样运行，和 core / tile 用的是同一份 ELF。只替换那一次取指，之后该地址照常从存储读。

在仓库根目录运行一个 RV32I 应用。`cosim` 自动装配和编译模型。若只需检查装配结果，可执行 `just subject ibex` 并查看 `build/subject/ibex/`。

```nu
just run-app hello_world target=riscv32i backend=cosim sim-opt=target=ibex --batch
```

在根目录执行 `nu --no-config-file crates/remu/simulator/simulators/cosim/tests/ibex.nu` 可检查启动结果，包括复位后首次访问机器态 CSR 时是否发生非法指令异常。
