# 066 · 按工作量和内存分配线程

- 状态：done
- 依赖：[065](065-thread-budgets.md)
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

以任务 065 完成时的工作树为基线，逐项复核正交表、交叉验证、网格和直方图的线程上限。已有串行入口保持不变，预算包含调用线程，保留数值、行序、首错和线程回收语义。

## 实施与验收

- [x] 以工作量、可分任务数和临时存储限制代替固定上限。
- [x] 对照不同预算和原实现，记录开销及适用边界，更新[架构](../architecture/README.md)和[基准](../benchmark/README.md)。
- [x] 完成选测、验证、分域检查和独立终审。

## 验证与评审

2026-12-27，仓库根目录，macOS arm64，Rust 1.101.0。

- 三位实施代理分别移除正交表、单元体积和直方图的固定上限。质量采样原本由工作量和预算决定，质量汇总只有两个独立指标列。主代理按折数、工作量及额外数组估算把交叉验证从双组扩展到多组。无新增依赖。
- 初版交叉验证在 1,024 行 4 列 8 折时分为三组，三轮均较慢。调整为每 65,536 个工作单位增加一个线程，复测时该例保持两组。其他小任务仍有退化，已在[基准](../benchmark/README.md#调整线程预算后的对照)列出。
- 分域只读检查复核折内数值、分组及错误顺序、非拟合模块的预算与内存限制。已增加中间组单独秩亏的回归。网格线程句柄仍与线程数成正比，既有分配语义不变，调用方应按实际可用额度传参。各阶段代理实际模型与推理强度未知。
- `cargo test-plan`、`cargo verify-changed`、`cargo quality`、`cargo dependency-audit`、`cargo coverage` 通过。新增测试的固定长度分块已按 Clippy 提示改用数组切片后复验。工作区行覆盖率 94.1%。完整差异经 `cargo test-plan --ci` 选中四个计算库与 test-perf。
- 四个修改的计算库均通过 `cargo +1.100.0 test --locked`、`cargo check --locked --target x86_64-pc-windows-msvc --all-targets` 和设置 `RUSTDOCFLAGS=-D warnings` 的 `cargo doc --locked --no-deps`，用 `-p` 指定包，调整分组后重跑拟合库。未实机运行 Windows 测试、注入系统线程创建失败或执行远程 CI。已核对文档相对链接、章节锚点和差异空白。
- `cargo ub-check cae-mesh cae-doe cae-post test-perf`、`cargo ub-check cae-fit` 均通过。性能分域检查复核四库原始计时和文档。
