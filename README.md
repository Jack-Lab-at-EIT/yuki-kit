# yuki-kit

采用 Apache-2.0 的 Rust CAE 算法工作区。

| Crate | 职责 |
| --- | --- |
| [`cae-doe`](ai-docs/architecture/cae-doe.md) | 全因子、响应面与正交设计，Pareto 分层、方差分析及 F 分布推断 |
| [`cae-fit`](ai-docs/architecture/cae-fit.md) | 稠密最小二乘、杠杆值、二次响应面、分组交叉验证与失拟统计 |
| [`cae-material`](ai-docs/architecture/cae-material.md) | 热物性表插值与积分、Cross 系列黏度和双域 Tait 比容与密度 |
| [`cae-mesh`](ai-docs/architecture/cae-mesh.md) | 线性四面体的质量、体积、边界、连通分量、路径与截面，以及三角曲面拓扑和面积加权 |
| [`cae-post`](ai-docs/architecture/cae-post.md) | 三维位移对齐、时序首次到达、等效应力、配对误差、分位数、直方图与曲线重采样 |
| [`test-perf`](ai-docs/architecture/test-perf.md) | 通用作用域计时、批量性能测试与五库基准示例 |
| [`xtask`](ai-docs/architecture/xtask.md) | 本仓库质量检查和 Git hooks 入口 |

```sh
cargo hooks install
cargo test-plan
cargo verify-changed
cargo quality
```

通用库消费者直接从公开上游获取固定版本，见[迁移说明](ai-docs/architecture/consumer-integration.md)。

[协作指南](AGENTS.md) · [架构](ai-docs/architecture/README.md) · [性能优化指南](ai-docs/standards/performance.md) · [性能基准](ai-docs/benchmark/README.md) · [任务进度](ai-docs/task-index.md)
