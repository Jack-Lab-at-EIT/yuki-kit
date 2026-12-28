# 064 · 网格路径建图与并行质量汇总

- 状态：done
- 依赖：[063](063-pareto-three-objectives.md)
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

按[性能优化指南](../standards/performance.md)测量 [cae-mesh](../architecture/cae-mesh.md) 的外边界、路径建图、连通性及查询。基线 d2c2cce，保持既有 API、面顺序、数值、首错和取消契约，不引入计算库依赖。

同时测量网格质量采样后的双列汇总，在现有线程额度内尝试并行分位选择。保持单线程和小输入路径、首个最差单元、错误顺序和工作线程回收。

## 实施与验收

- [x] 分阶段定位热点，用 test-perf 交替复测热点和完整流程，撤回无稳定收益的方案。
- [x] 合成输入差分、失败及重用回归，同步[基准](../benchmark/cae-mesh/README.md)，执行选测和独立评审。
- [x] 用多种规模和分布核对不同线程额度的质量报告与耗时。

## 验证与评审

2026-12-27，仓库根目录，macOS arm64，Rust 1.101.0。

- 主代理优化建图。初测 grid(25) 的边界、建图、连通、查询中位数为 7.60、16.19、0.98、5.04 ms。尝试在共享展开函数内单独处理单项，改为仅在距离计算中推迟展开，保留通用展开的行为。提前读取共享面坐标没有额外稳定收益，撤回该改动。
- 临时驱动对照 d2c2cce 的面心到单元中心距离。100 万组有限输入均分为普通小数、平移、混合指数、次正规范围和极大尺度，成功值按位一致，失败诊断一致。回归测试覆盖首次舍入位置和多尺度相消。
- 数值分域只读检查核对加法顺序、缩放、展开容量、错误和取消路径。
- 实施代理在原线程预算内并行汇总质量分布。38.4 万个扰动单元、4 线程的完整耗时降低约 6%。三组路径流程中位数下降约 7% 至 11%。见[实测范围与波动](../benchmark/cae-mesh/README.md#路径建图与质量汇总)。
- 并发分域只读检查核对预算、回收、串行回退、首错及并列首项，已同步架构说明。未注入操作系统线程创建失败。
- `cargo test-plan`、`cargo verify-changed`、`cargo quality`、`cargo dependency-audit`、`cargo coverage` 通过。工作区行覆盖率 94.0%，cae-mesh 95.1%。完整差异经 `cargo test-plan --ci` 选中 cae-mesh 和 test-perf。
- `cargo +1.100.0 test --locked -p cae-mesh`、`cargo check --locked --target x86_64-pc-windows-msvc -p cae-mesh --all-targets` 和设置 `RUSTDOCFLAGS=-D warnings` 的 `cargo doc --locked --no-deps -p cae-mesh` 通过。未运行 Windows 测试或远程 CI。
- 性能与文档分域只读检查按三轮原始记录复核两张表和架构说明，未发现阻断问题。阈值探索中的 10,368 和 16,464 单元两组未保留原始计时，无法独立复核。已检查相对链接和差异空白。
- `cargo ub-check cae-mesh test-perf` 通过 79 + 7 项，含并行汇总回归。分域检查与终审的模型和推理强度均未知。
