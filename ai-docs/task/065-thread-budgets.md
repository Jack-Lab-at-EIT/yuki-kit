# 065 · 工作区并行计算检查

- 状态：done
- 依赖：[064](064-mesh-paths.md)
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

检查七个 crate 的计算粒度、共享状态和线程开销。保留既有接口的串行行为，按需为独立批量工作增加显式线程预算，包含调用线程。以 d2c2cce 加任务 064 为基线，无新增依赖。小任务串行，保留输入顺序、浮点运算顺序和首错语义。

## 实施与验收

- [x] 检查正交设计、交叉验证、物性求值、网格质量与逐单元体积、直方图、计时器和 CLI。
- [x] 用 test-perf 对照多种输入规模，保留有稳定收益的实现，记录资源成本和限制。
- [x] 完成选测、工作区检查、独立评审和[基准](../benchmark/README.md)更新。

## 验证与评审

2026-12-27，仓库根目录，macOS arm64，Rust 1.101.0。

- 三位实施代理分别处理正交表、交叉验证、直方图。主代理处理逐单元体积，与质量采样共用分段执行和回收逻辑。原有串行接口不改变调用方式。详见[线程预算](../architecture/README.md#线程预算)及[实测](../benchmark/README.md#并行计算)。
- Pareto 层序、补偿求和、时序提前停止和面配对依赖处理顺序。单点物性、应力和单次推断保留串行，物性额外对照外层分块。计时器继续按线程本地计时后合并，CLI 继续由 Cargo 及测试运行器安排并行。未逐函数制作并行原型。
- 分域检查发现前组训练失败仍等待后组全部折，已增加折间停止标志和测试，并复测正常与秩亏输入。并发检查确认体积、质量和直方图的回收与原始下标，文档补充实际可用预算。基准检查复核三轮数据和启用条件，表中按分块推算的线程数注明为计划值。各阶段代理实际模型与推理强度未知。
- `cargo test-plan`、`cargo verify-changed`、`cargo quality`、`cargo dependency-audit`、`cargo coverage` 通过。行覆盖率工作区 94.1%，四个修改的库为 94.7% 至 96.7%。按全量差异运行 `cargo test-plan --ci` 选中四个计算库与 test-perf。
- 四个修改的计算库通过 `cargo +1.100.0 test --locked`、`cargo check --locked --target x86_64-pc-windows-msvc --all-targets` 和设置 `RUSTDOCFLAGS=-D warnings` 的 `cargo doc --locked --no-deps`，各命令用 `-p` 指定包。停止检查修复后单独重跑 cae-fit。未注入系统线程创建失败，未运行 Windows 测试或远程 CI。
- `cargo ub-check cae-mesh cae-doe cae-fit cae-post test-perf` 通过，修复后重跑 `cargo ub-check cae-fit` 通过。独立终审覆盖全部 25 个文件及折间停止检查，未发现阻断问题。已核对相对链接、章节锚点和差异空白。
