# 063 · 三目标分层检索优化

- 状态：done
- 依赖：[062](062-test-perf.md)
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

以 b3dcab7 为基线，用 [test-perf](https://github.com/Jack-Lab-at-EIT/yuki-kit/blob/79cdf14d4014fb624a27323c72643fa65d5a6140/ai-docs/architecture/test-perf.md) 交替测量 [cae-doe](../architecture/cae-doe.md) 的三目标非支配分层和前沿，减少每次查询扫描的行数。保持方向、并列、顺序、分配错误和线性额外空间，计算库不引入计时依赖。扩展复测范围至 cae-fit、cae-post、cae-material 和 test-perf。

## 实施与验收

- [x] 对照随机点、单层、支配链及重复点，比较新旧输出和耗时，不保留无稳定收益的路径。
- [x] 用相同计时工具复核拟合、后处理和物性热点，检查计时工具自身开销及对照方法，按实测决定取舍，保留所有现有契约。
- [x] 编写以 test-perf 时间线、关键路径和热点为主的优化指南，验证示例和索引。
- [x] 补回归测试和[基准](../benchmark/cae-doe/README.md)，完成选测、Miri 及独立复核。

## 验证与评审

2026-12-27，仓库根目录，macOS arm64，Rust 1.101.0。

- 主代理实现三目标投影索引、短批次计时汇总及[时间线指南](../standards/performance.md)。三位实施代理分别处理决定系数、物性表和曲线对齐。各库使用 `test_perf::compare` 对照，见[基准](../benchmark/README.md)。无新增依赖或兼容路径。
- 首版逐层分配在长支配链上退化，改用单点直接存储和双端队列。4,096 组三目标、10,000 组拟合、10,000 组曲线和 1,194,153 组物性积分与基线对照一致。物性表利用严格正且有限的等步长完成节点验证，避免重复遍历。
- 计时汇总试过两次选秩，未稳定获益。短批次改为排序纳秒字段，保留完整时长回退。运行 `cargo run --release --locked -p test-perf --example timeline`，核对首层行号和输出，观察到基线筛选占 97.2%，再关闭事件记录对照局部和端到端。
- 三项独立只读检查覆盖投影、计时器、数值边界、示例及文档。补充等距前缀失效的错误优先级、长链内存与时间线边界说明。代理实际模型和推理强度未知。
- `cargo test-plan`、`cargo verify-changed`、`cargo quality`、`cargo dependency-audit`、`cargo coverage` 通过。工作区行覆盖率 94.0%，test-perf 99.0%（含内联测试）。按完整差异执行 `cargo test-plan --ci` 选中四个计算库及 test-perf。
- `cargo ub-check cae-doe cae-fit cae-material cae-post test-perf` 通过 112 项。五个变更包均通过 Rust 1.100.0 锁定测试、Windows x86_64-pc-windows-msvc 全目标编译及 rustdoc 警告检查。未运行 Windows 测试或本分支远程 CI。
- 独立终审覆盖全部 23 个文件，复跑时间线示例，无阻断发现。已检查相对链接、格式和差异空白。
