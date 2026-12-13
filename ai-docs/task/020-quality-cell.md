# 020 · 批量质量计算保留数值越界单元编号

- 状态：done
- 依赖：[017](017-mesh-consumers.md)
- 创建 / 更新：2026-12-14 / 2026-12-14

## 目标与验收

Panta 的质量统计在极薄正向四面体上遇到不可表示的半径比时丢失单元编号。按[网格契约](../architecture/cae-mesh.md)在批量采样时保留原始零基编号，串并行按输入顺序返回首错。单元指标接口和截面继续使用原数值范围错误。按[评审规范](../standards/validation-and-review.md)检查新错误分支与消费者影响。

## 验证与评审

- 2026-12-14，仓库根目录，macOS arm64，Cargo 1.100.1。修复前 `cargo test --locked -p cae-mesh range_error_identifies_first_cell_across_blocks` 收到不带编号的 NumericRange，修复后串行和四线程均报告单元 2，优先于后一块的缺失节点。单独计算仍返回 NumericRange。
- `cargo test-plan` 选中 cae-mesh。`cargo verify-changed`（27 项单测及文档测试）、`cargo quality`、`cargo ub-check`、`cargo dependency-audit` 通过。
- `gpt-6.1-terra`（`medium`）复核接口与首错顺序，`gpt-6.2-sol`（`medium`）独立检查完整差异，未发现新增问题。产品错误映射在 Panta 单独验证。
