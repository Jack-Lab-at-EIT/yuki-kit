# 018 · 截面容差位图与共享测试迁移

- 状态：done
- 依赖：[017](017-mesh-consumers.md)
- 创建 / 更新：2026-12-14 / 2026-12-14

## 目标与范围

在 [cae-mesh](../architecture/cae-mesh.md) 内用位图标记超出容差的节点，保持公开接口、逐节点最小容差、交点、定向和取消语义。按[验证规范](../standards/validation-and-review.md)对照内存和计算结果。在 ai-docs/benchmark/cae-mesh/README.md 和 crates/cae-mesh/examples/mesh_benchmark.rs 分别保留结果和独立测量入口，同步消费仓指引。

## 验证与评审

测试源自 Apache-2.0 代码，涉及网格、计算额度和目录发布。共用算法的数值、几何、并发和目录事务在 kit 验证；产品侧保留区域、分组、诊断和回收行为。

实测数据见[网格基准](../benchmark/cae-mesh/README.md)。每点标记从 8 字节缩到 1 位。复用浮点数组但重复投影的候选耗时约 86 ms，已移除。分领域评审后补齐投影两轮取消检查及测试，将额度回收测试改为有界断言。

2026-12-14，仓库根目录，macOS arm64、Rust 1.100.1。cargo test-plan、cargo verify-changed、cargo quality、cargo ub-check、cargo dependency-audit 均通过。Miri 分别完成 26、34、27 和 1 项。首次整合时的重复排队测试引用了缺失辅助函数，已删除重复项并复验。release 示例三种模式均成功。最终独立评审核对位图、迁移来源和基准索引，无剩余阻塞项。非本机平台由 CI 验证。
