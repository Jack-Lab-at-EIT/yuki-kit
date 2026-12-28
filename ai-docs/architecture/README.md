# 架构总览

工作区包含互不依赖的 `cae-doe`、`cae-fit`、`cae-material`、`cae-mesh`、`cae-post` 算法库、五库性能测试二进制 `cae-bench` 和仓库 `xtask` CLI。CLI 使用上游 `yuki-xtask` 工程工具。

| Crate | 职责 |
| --- | --- |
| [`cae-doe`](cae-doe.md) | 全因子、响应面与正交设计，Pareto 分层、方差分析及 F 分布推断 |
| [`cae-fit`](cae-fit.md) | 稠密最小二乘、杠杆值、二次响应面、分组交叉验证与失拟统计 |
| [`cae-material`](cae-material.md) | 热物性表插值与积分、Cross 系列黏度和双域 Tait 比容与密度 |
| [`cae-mesh`](cae-mesh.md) | 线性四面体的质量、体积、边界、连通分量、路径与截面，以及三角曲面拓扑和面积加权 |
| [`cae-post`](cae-post.md) | 三维位移对齐、时序首次到达、等效应力、配对误差、分位数、直方图与曲线重采样 |
| [`cae-bench`](cae-bench.md) | 五库合成负载、结果预检与批量性能测量 |
| [`xtask`](xtask.md) | 本仓库检查策略、命令行与 Git hooks |

产品维护领域数据、应用编排和 UI。[消费者迁移](consumer-integration.md)说明通用库来源。历史任务链接指向迁移前的架构文档。

## 线程预算

原有串行入口不自动启动线程。需要并行时，使用带线程预算的接口，传入 `NonZeroUsize`。额度包含调用线程，设为 1 即串行。应传入实际可用线程数，避免将整数最大值当作自动探测。库根据可拆分的任务数、工作量和临时数组开销缩减预算，不探测 CPU 数量。线程栈及调度开销另计。外层已经并行时，应在各调用之间分配总额度。各阶段的启用条件和失败语义见对应模块，实测取舍见[并行基准](../benchmark/README.md#并行计算)。

| 模块 | 可指定预算的入口 | 分工方式 |
| --- | --- | --- |
| [试验设计](cae-doe.md) | `orthogonal::generate_into_with_threads` | 按整行写入正交表 |
| [拟合](cae-fit.md) | `diagnostics::cross_validate_with_threads` | 各组独立训练，按原行号合并预测 |
| [网格](cae-mesh.md) | `quality::tet_quality_by`、`quality::tet_quality_with_threads`、`volume::cell_volumes_by_with_threads` | 按单元采样或计算体积，按列汇总质量 |
| [后处理](cae-post.md) | `distribution::histogram_with_threads`、`alignment::fit_with_threads`、`alignment::Fit::residuals_with_threads` | 分段计数、按块归并拟合矩或按区间写入残差 |

[物性](cae-material.md)支持单点求值和串行批量查表，跨线程由调用方分块。[基准二进制](cae-bench.md)使用上游 yuki-perf 测量五库。比较耗时时保持两版交替执行，避免彼此争用资源。[仓库命令](xtask.md)按检查顺序报告失败，构建与测试的并行度由 Cargo 和测试运行器管理。
