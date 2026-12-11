# 010 · 对齐通用工程规范

- 状态：done
- 依赖：001
- 创建 / 更新：2026-12-11 / 2026-12-11

## 范围与验收

对照 Panta 的通用规范，补齐 kit 的注释、Rust/Cargo、测试、依赖获取、仓库文件、代码生命周期和文档维护约定。保留 kit 现有 CI、Git hooks、平台 feature 和项目依赖边界。更新规范索引与 `AGENTS.md`，核对规则指向实际存在的入口。使用本地链接检查和 diff 空白检查验收。

## 验证记录

依据 Panta `621e0cae` 的通用规范补齐所有主题入口。Rust、Cargo、依赖获取沿用 kit 的现有工具链、CI 和 feature 约束。在 kit 根目录检查变更 Markdown 的相对链接、代码围栏、任务索引状态与 `git diff HEAD --check`，均通过。 [Panta 通用规范索引](https://github.com/Jack-Lab-at-EIT/panta/blob/621e0caef6b501b78edbe161eecb9d16d24ea78c/ai-docs/standards/README.md)
