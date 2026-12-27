# 067 · 交叉验证与直方图性能复测

- 状态：done
- 依赖：[066](066-adaptive-threads.md)
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

基线 c10caa6。用 test-perf 复测短任务的分组成本和批量计算热点，优化交叉验证的重复训练和直方图计数。保持接口、调用方预算、输入次序、浮点结果及首错。无新增依赖。

## 实施与验收

- [x] 对照串行与不同线程预算，记录完整调用、关键阶段和适用边界。
- [x] 差分与错误回归，更新[基准](../benchmark/README.md)，完成选测及独立评审。

## 验证与评审

2026-12-27，仓库根目录，macOS arm64，Rust 1.101.0。

- 主代理优化 QR 分解与响应求解。初测 2,048 行 8 列的分解约 154 μs，求解约 9 μs。按块取绝对值的位序峰值并拆出投影因子检查，保留运算顺序。尝试缩放量为 1 时单独跳过除法，收益不稳定，已撤回。
- 临时驱动以种子 23 生成 50,000 组矩阵及响应，行数 4 至 27、列数 1 至 4，含正负零、极端量级、次正规、无穷和 NaN。30,165 组成功的系数和杠杆值与基线逐位相同，其余错误一致。
- QR 分域只读检查未发现阻断问题。已把符号零断言改为位比较，重跑该项 Miri 测试通过。各阶段代理实际模型和推理强度未知。
- 实施代理优化近似等距边界的箱号估算，以实际边界核对归属。10,000 组差分计数及错误与基线一致。额外限制线程数的方案未稳定获益，保留原有调度。直方图只读检查未发现阻断问题，记录了样本集中在错位区间的额外开销。
- 并行实施期间首次选测遇到未格式化的试验代码，定稿后 `cargo test-plan`、`cargo verify-changed`、`cargo quality`、`cargo dependency-audit`、`cargo coverage` 通过。工作区行覆盖率 94.2%，cae-fit 97.0%，cae-post 94.8%。
- `cargo ub-check cae-fit` 与 `cargo ub-check cae-post test-perf` 通过 28 + 38 + 7 项。两库分别通过 `cargo +1.100.0 test --locked`、`cargo check --locked --target x86_64-pc-windows-msvc --all-targets` 及设置 `RUSTDOCFLAGS=-D warnings` 的 `cargo doc --locked --no-deps`，均用 `-p` 指定包。未运行 Windows 实机测试和远程 CI。
- 性能评审核对三轮记录与基准表，独立终审覆盖全部 9 个文件，无阻断发现。按完整差异执行 `cargo test-plan --ci` 选中 cae-fit、cae-post 和 test-perf。已核对文档链接、锚点、格式和差异空白。
