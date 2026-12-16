# 010 · 对齐通用工程规范

- 状态：done
- 依赖：001
- 创建 / 更新：2026-12-11 / 2026-12-11

## 范围与验收

保留 kit 现有 CI、Git hooks、平台 feature 和项目依赖边界。更新规范索引与 `AGENTS.md`，核对规则指向实际存在的入口。使用本地链接检查和 diff 空白检查验收。

## 验证记录

Rust、Cargo、依赖获取沿用 kit 的现有工具链、CI 和 feature 约束。在 kit 根目录检查变更 Markdown 的相对链接、代码围栏、任务索引状态与 `git diff HEAD --check`，均通过。
