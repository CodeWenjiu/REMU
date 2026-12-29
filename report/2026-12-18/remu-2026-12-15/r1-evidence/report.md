# R1 · 跨节点通信验证报告

**验收结论：Mailbox 和 I²C 两项测试均通过。** 两项测试的发送端和接收端均输出 `PASS`，退出码均为 `0`。接收数据的数量、内容和顺序均与预期一致。

| 测试项 | 节点 0（发送端）ISA | 节点 1（接收端）ISA | 退出码 | 发送端 / 接收端 | 原始日志 |
|---|---|---|---:|---|---|
| Mailbox | `riscv32i` | `riscv32im` | 0 | PASS / PASS | [mailbox.log](mailbox.log) |
| I²C | `riscv32i` | `riscv32i` | 0 | PASS / PASS | [i2c.log](i2c.log) |

## 测试环境与版本

- 实测版本：`master` 分支的 `c59efb4ba0bde2dc5669f0877ede7c342ebae58b`。测试前工作区干净，本次仅新增本报告和两份原始日志。
- 需求文档指定的基线版本：`9a03ffd74a0487143d0e797ec0629ae12fae85a6`。虽然实测版本与基线不同，但两条测试命令仍与实测版本根目录 `README.md` 中的示例一致。
- 运行方式：两个节点均使用内置 `remu` 后端。从 `remu` 根目录分别执行以下命令，每条运行一次，主机端超时上限为 300 秒。
- 日志记录：原始日志包含标准输出和标准错误。已根据日志中的 `remu_tui` 启动参数核对各节点的 ISA 配置。

## Mailbox：跨节点中断接收

```sh
nix develop --command bash -c 'just run-app comm_test app-args=mailbox:tx target=riscv32i comm_test app-args=mailbox:rx target=riscv32im --batch'
```

发送端依次发送三个 32 位数据字，最后发送 `0` 作为结束标记。接收端收到结束标记后就结束测试，不会自行比对数据，因此不能仅凭 `rx PASS` 判断数据是否正确。

单独核对接收端中断处理程序的输出后，确认恰好收到三个数据字，依次为 `0xc0de0001`、`0xc0de0002`、`0xc0de0003`，与预期一致。

## I²C：通过共享寄存器交换数据

```sh
nix develop --command bash -c 'just run-app comm_test app-args=i2c:tx comm_test app-args=i2c:rx --batch'
```

两个节点都是 I²C 主设备，通过地址为 `0x48` 的共享寄存器设备交换数据，并非点对点直连。发送端向寄存器 `0x10` 至 `0x13` 写入四个字节，再向寄存器 `0x14` 写入完成标志 `0x5a`。

接收端读取并比对了数据。另行核对日志后，确认恰好收到四个字节，按接收顺序为 `de ad be ef`（十六进制），与预期一致。

## 结论与局限

本次测试仅验证了两种通信方式在上述输入和配置下能够正确传递数据。UART 输出经过缓冲，不能用日志行的先后顺序推断跨节点事件的实际时序。两项测试均不能证明消息传递具有确定性，也不能据此推断物理总线延迟或判断多个 RTL 实例能否同时正确运行。
