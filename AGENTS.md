# 仓库协作指南

`yuki-kit` 是面向多个产品的 Rust 基础库仓库，采用 Apache-2.0。工作区包含从 Panta 迁入的 `yuki-platform`、共享工程工具库 `yuki-xtask` 和本仓库 CLI。已实现能力与工作进度以[任务索引](ai-docs/task-index.md)为准。

## 工作入口

| 工作 | 入口 |
| --- | --- |
| 确认 crate 职责、迁移范围和消费者接入 | [架构总览](ai-docs/architecture/README.md) |
| 新增依赖、编写接口、运行检查 | [工程规范](ai-docs/standards/README.md) |
| 开始任务、查前置条件、登记结果 | [任务索引](ai-docs/task-index.md)、[任务模板](ai-docs/task/_template.md) |

## 工作约定

只阅读当前任务涉及的架构与规范。替换实现时按[代码生命周期](ai-docs/standards/code-lifecycle.md)清理旧代码、调用和配置。兼容例外须在任务登记原因、验证和退出条件。

- 实施前创建或更新一个任务文件，使用 `ai-docs/task/NNN-kebab-case.md` 并同步索引。任务范围变化先更新任务。长期契约写入架构，工程规则写入规范，实际结果记入任务。
- `yuki-*` 提供可独立构建和维护的 Rust API。依赖从产品仓指向 kit，产品领域、应用编排、构建策略和 UI 适配由各产品维护。新增 crate 或跨层依赖时，先核对[分层与依赖](ai-docs/standards/layering.md)。
- 修改接口时保留已用到的行为契约，覆盖失败路径。系统差异集中在平台实现。新增代码遵循[注释规范](ai-docs/standards/comments.md)、[Rust](ai-docs/standards/rust.md)和[测试规范](ai-docs/standards/testing.md)。文件、产物与文档分别遵循[仓库文件规范](ai-docs/standards/repository-hygiene.md)和[文档规范](ai-docs/standards/documentation.md)。
- 只运行当前仓库实际存在的验证入口。根据变更范围检查格式、依赖、行为和目标平台，按[验证与评审](ai-docs/standards/validation-and-review.md)记录结果。
- GitHub 仓库、PR 和 Actions 使用已认证的 `gh` CLI。提交、推送、合并和改写共享历史须有当前会话的明确授权。有授权时按[提交规范](ai-docs/standards/commits.md)操作。

## 构建与评审

- 日常验证先运行 `cargo test-plan`，再运行 `cargo verify-changed`。完整验证使用 `cargo quality`；平台能力按默认及全 feature 在目标系统运行。见[CI 与质量入口](ai-docs/standards/ci.md)。
- 大量独立迁移由主代理确定契约后按文件分工，由 `gpt-6-luna`（high）实施。非平凡改动按领域由 `gpt-6.1-terra`（medium）只读检查，修复后由未参与实现的 `gpt-6.2-sol`（medium）终审。
- 在工作分支开发，通过 PR squash 合并。使用 `cargo hooks install` 安装 hooks。任务记录实际验证和清理。
