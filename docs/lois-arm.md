# robot_arm：Lois v1 模型与验证

`robot_arm` 默认使用 `crates/app/bins/robot_arm/lois_arm/arm.xml` 和同目录的 49 个 STL 网格。模型来自 `lois_arm_urdf_mujoco_v1.zip`，场景采用原演示的相机取景，并在 `z=0` 保留棋盘格地面，供碰撞和鼠标选点使用；运行时不需要压缩包、Python 或 URDF 转换。

在仓库根目录的 Nix 开发环境中运行：

```sh
just run-app robot_arm --platform host                 # 交互控制
just run-app robot_arm --batch                          # RISC-V，持续执行至关闭窗口
just run-app robot_arm app-args=demo --platform host   # 原作者的 7.2 秒演示
just run-app robot_arm app-args=replay --platform host # 无窗口回放内置路径
```

## 机械设计与模型文件

模型来自 2026-12-12 的 SolidWorks 装配体 `机械臂_J1-J7总装.SLDASM`。原交付包 SHA-256 为 `514a81040a64a668245736c21c2a4b8c6657632179d8804de3be3c9eb035d0b1`。三个模型共用相对路径 `meshes/` 下的网格，移动时请保留目录结构。

| 文件 | 用途 |
|---|---|
| [arm.xml](../crates/app/bins/robot_arm/lois_arm/arm.xml) | remu 使用的 MuJoCo 闭环模型，7 个位置执行器、11 个活动坐标。 |
| [arm_fixed_grip.urdf](../crates/app/bins/robot_arm/lois_arm/arm_fixed_grip.urdf) | 六轴模型，夹爪固定在 CAD 开口，适合首次导入 Isaac Sim 和核对 `tool0`。 |
| [arm.urdf](../crates/app/bins/robot_arm/lois_arm/arm.urdf) | 夹爪可动的树形模型，未施加闭环约束。 |
| [joints.csv](../crates/app/bins/robot_arm/lois_arm/joints.csv) | 11 个关节的父子关系、零位轴心、局部偏移、轴向和示例限制。 |
| [parts.csv](../crates/app/bins/robot_arm/lois_arm/parts.csv) | 121 个零件实例或简化件的来源、刚体归属、外观、面数、假定密度和估算质量。 |

- 基座固定，原点在底板下表面中心。+X 沿 J2 到 J3 的水平投影，+Z 向上。模型长度用米、角度用弧度。CAD 折叠零位尚未与实机编码器对齐。
- J2 反装，输出端属于 U 形件，电机壳随大臂转动。J2 到 J3 轴距 264 mm，J3 到 J4 轴距约 235.33 mm。J6 与 J7 同轴。`tool0` 位于两块触觉面中心的中点，局部 +Z 指向夹指前端。
- 49 个 STL 共 445,712 个三角面。手腕相机和夹指触觉模块只有外形，没有传感器仿真。PCB 和轴承经过简化，未包含柔性线束和部分紧固件。
- MuJoCo 模型使用重力补偿，关闭机械臂内部碰撞，通过 24 个简化碰撞体与环境交互。外部物体可设 `contype="2" conaffinity="1"`。惯量由几何和假定密度估算，增益、输出限制、摩擦、行程均为示例值。不能据此推断实机扭矩、关节极限、碰撞安全或抓取力，也不能直接向电机下发演示轨迹。

## 夹爪几何与 URDF

[gripper.rs](../crates/app/bins/robot_arm/src/gripper.rs) 移植了交付包的平面连杆公式。`geometry(j7_rad)` 接受 `0..=1.28349200494` rad，越界或非有限输入返回 `None`。`gap_mm` 为触觉面之间的理想净距，未计入软垫压缩、机械止挡和零点偏差；每指行程约 33.57 mm。

| J7（rad） | 每侧连杆角 `bar_rad`（rad） | 每侧滑块位移 `slide_m`（m） | 理想净距（mm） |
|---:|---:|---:|---:|
| 0（`cad`） | 0 | 0 | 67.130 |
| 0.55（`inspect`） | -0.742290 | 0.015477 | 36.176 |
| 1.1（演示最大目标） | -1.243582 | 0.029785 | 7.560 |
| 1.283492（理想闭合） | -1.357999 | 0.033565 | 0.000 |

**MuJoCo 只控制 J7**，其余四个关节由两条 `connect` 约束带动。`arm.urdf` 没有闭环，运动学预览时按名称设置 J7，并将 `bar_rad` 同时用于 `bar_R`、`bar_L`，将 `slide_m` 同时用于 `slide_R`、`slide_L`。要模拟物理抓取，还需把 `rod1`、`rod2` 上的 `loop_1`、`loop_2` 锚点分别连接到 `jaw1`、`jaw2` 的局部原点，并校准驱动。锚点坐标见 `arm.xml`。

首次导入 Isaac Sim 时，建议使用固定夹爪版，固定基座，保留文件中的碰撞体和固定关节，先关闭自碰撞。确认底面在 `z=0`、J1～J6 为零后，先做位置保持或运动学测试，可单独转动 J3 离开折叠位。两份 URDF 的机器人同名，请分场景导入。交付方报告三个模型在 MuJoCo 中比对过 101 组构型，两份 URDF 经 `urdf-usd-converter 0.3.2` 转换回读均有 12 个刚体、49 个可见网格和 24 个碰撞体；未在 Isaac Sim 中验证 PhysX。

## 交互控制与回放

交互控制和回放均从全零 `cad` 姿态出发，每 16 ms 求解一次位置 IK。J1～J6 控制 `tool0`，J7 在 0～1.1 rad 间独立开合，四个被动关节交给 MuJoCo。RISC-V 的 `qpos[10]` 在 `0x68`，原有时间和状态寄存器地址不变。

原来的七轴指令文件不再兼容。以下命令用新路径生成六轴指令，并分别回放零延迟和延迟一拍的情况。输出文件必须尚不存在。

```sh
just run-app robot_arm app-args=track:target/lois.csv --platform host
just run-app robot_arm app-args=play:0:target/lois.csv:target/lois-0.csv --platform host
just run-app robot_arm app-args=play:1:target/lois.csv:target/lois-1.csv --platform host
```

本次共 475 个周期，IK 全部成功。只统计 350 个运动周期，按每周期下发指令前的实际位置与当期目标比较，跟踪 RMS 为 10.268 mm，延迟 16 ms 后为 11.875 mm。路径与模型都已更换，不能直接与旧实验比较。

## 原始演示与独立正向运动学校验

```nu
with-env { REMU_ARM_MODEL: (pwd | path join crates/app/bins/robot_arm/lois_arm/arm.xml) } {
    cargo test -p app_robot_arm tool0_matches_mujoco -- --ignored --nocapture
}
```

- 每 1 ms 更新 7 个位置目标并步进一次，共 7,200 步。J1～J6 驱动主臂；J7 独立驱动夹爪转盘，峰值目标 1.1 rad。四个被动关节由 MuJoCo 的两组闭环约束求解。
- Rust 从 `tool0` 沿父刚体回溯得到六轴主链，把工具点相对 `link6` 的位置和旋转计入末端变换。窗口轨迹也跟随 `tool0`，不是腕部原点。
- 独立测试中，Rust 对 `cad`、`inspect` 和每步提交后读回的实际关节角计算正向运动学。`tests/tool0.c` 用 MuJoCo SDK 加载模型，读取关键帧或写入每步全部 11 个位置，再调用 `mj_forward` 读取 `site_xpos` 和 `site_xmat`。比较世界系位置的欧氏距离、两姿态间的最短旋转角。C 校验器只在此测试中编译，不参与应用构建。

## 本次结果（MuJoCo 3.14.0）

| 指标 | RMS | 最大值 | 最大值判据 |
|---|---:|---:|---:|
| 工具点位置差（7,202 组） | 0.119 µm | 0.458 µm | ≤ 1 µm |
| 姿态角差（7,202 组） | 0.116 µrad | 0.422 µrad | ≤ 10 µrad |
| 夹爪闭环约束分量绝对值（运动期间） | — | 0.000195 mm | < 0.2 mm |

模拟时间 7.2 s，J7 实测峰值 1.099846 rad，对应理想净距 7.567 mm。逐步用 J7 回读角度计算左右连杆和滑块位置，与 MuJoCo 被动关节读数相比，最大角度差为 6.993 µrad，最大位移差为 0.219 µm。

`cad` 和 `inspect` 的工具点世界坐标分别为 `[-250.82259, -0.26500, 148.48623] mm`、`[-58.88890, 33.67479, 676.81891] mm`。

这些差值衡量的是**相同关节状态下两套运动学计算的一致性**，不是目标轨迹跟踪误差，也不代表实机精度。模型中的质量、惯量和伺服参数仍需实机标定。
