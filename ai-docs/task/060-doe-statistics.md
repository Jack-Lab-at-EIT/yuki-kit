# 060 · 多目标、试验分析与统计计算

- 状态：done
- 依赖：[059](059-post-metrics-review.md)
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

按[分层](../standards/layering.md)保持三个库独立、只用标准库。扩展 [cae-doe](../architecture/cae-doe.md)、[cae-fit](../architecture/cae-fit.md) 与 [cae-post](../architecture/cae-post.md)。保留既有接口和网格质量分位秩。

## 实施与验收

- [x] 第八批，多方向 Pareto 支配、前沿和分层。检查并列、重复点与非有限输入。
- [x] 第九批，正交设计生成、水平及两列组合平衡验证。覆盖容量、非法水平和失衡。
- [x] 第十批，平衡全因子的主效应、双因子交互、纯误差与方差分析。验证重复、缺失与自由度。
- [x] 第十一批，决定系数、调整和预测决定系数、交叉验证、失拟统计。覆盖常量、欠秩及重复分组。
- [x] 线性分位数、直方图、批量重采样和公共区间对齐。覆盖端点、越界、非有限数据。
- [x] F 分布上尾、均值和方差比置信区间。对照高精度参考与解析值，记录适用范围。
- [x] 同步架构和基准，完成工作区验证、分领域评审与终审。

## 验证与评审

2026-12-27，仓库根目录，macOS arm64，Rust 1.101.0。

- 三位实施代理分别负责 Pareto 与正交表、回归诊断、分布统计与重采样。主代理实现方差分析和统计推断，复用后处理插值函数，集成导出、打包清单与文档。三库经 `cargo tree --locked -e features` 逐包核对，无新增依赖或兼容分支。对照脚本和构建产物仅位于忽略目录。
- 四项分领域只读检查覆盖算法边界、结构、性能与回归。修复接近 1 的上尾临界值舍入、预测残差平方和溢出、极小插值权重与斜率问题、组内大响应相消。Miri 首次运行发现平方幂函数的末位差异，改用乘法。
- 终审和主代理均发现相消还可能跨越多个组合，前序同领域检查漏掉了该输入。改为先汇总边际均值再中心化，保留交互计算的低位。终审另发现极小正 F 值下溢行为和失拟检验不一致，统一返回 `NumericRange`。两项均加入回归。代理模型和推理强度均未知。
- [试验分析](../benchmark/cae-doe/README.md)记录 80 组有理数平方和、359 个 F 上尾和 450 次区间回代对照，含排除条件与误差。同步[交叉验证](../benchmark/cae-fit/README.md)和[后处理](../benchmark/cae-post/README.md)实测。
- `cargo test-plan` 和 `--ci` 选中三个变更库。`cargo verify-changed`、`cargo quality`、`cargo dependency-audit`、`cargo coverage` 均通过。行覆盖率含内联测试，cae-doe 94.8%，cae-fit 96.6%，cae-post 94.1%，工作区 93.3%。
- `cargo ub-check cae-doe cae-fit cae-post` 通过 78 项，最后一次 F 下溢修复后另跑 `cargo ub-check cae-doe` 通过 24 项。三个库分别通过 Rust 1.100.0 锁定依赖测试、Windows x86_64-pc-windows-msvc 全目标编译检查和将警告视为错误的 rustdoc 检查。Windows 未执行测试，未运行远程 CI。
- 独立终审复核修复后的完整 25 文件差异，未发现剩余阻断问题。仓内链接和 `git diff HEAD --check` 通过。
