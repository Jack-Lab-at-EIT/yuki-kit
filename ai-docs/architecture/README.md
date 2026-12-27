# 架构总览

工作区包含互不依赖的 `cae-doe`、`cae-fit`、`cae-material`、`cae-mesh`、`cae-post` 算法库和仓库 `xtask` CLI。CLI 使用上游 `yuki-xtask` 工程工具。

| Crate | 职责 |
| --- | --- |
| [`cae-doe`](cae-doe.md) | 全因子、面心中心复合与 Box–Behnken 试验设计 |
| [`cae-fit`](cae-fit.md) | 稠密最小二乘、杠杆值与二次响应面 |
| [`cae-material`](cae-material.md) | 热物性表插值与积分、Cross 系列黏度和双域 Tait 比容与密度 |
| [`cae-mesh`](cae-mesh.md) | 线性四面体的质量、体积、边界、连通分量、路径与截面，以及三角曲面拓扑和面积加权 |
| [`cae-post`](cae-post.md) | 三维位移对齐、时序首次到达、等效应力与配对误差统计 |
| [`xtask`](xtask.md) | 本仓库检查策略、命令行与 Git hooks |

产品维护领域数据、应用编排和 UI。[消费者迁移](consumer-integration.md)说明通用库来源。历史任务链接指向迁移前的架构文档。
