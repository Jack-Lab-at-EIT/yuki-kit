# 027 · 验证范围与 Panta 升降级清单

- 状态：done
- 依赖：[024](024-budget-snapshot-install.md)、[025](025-agent-core.md)
- 创建 / 更新：2026-12-14 / 2026-12-14

## 范围与验收

- [#23](https://github.com/Jack-Lab-at-EIT/yuki-kit/issues/23) 对照 CLI、分层策略及 weekly.yml 更新 xtask 和测试说明，区分 Agent Miri、可选 feature 测试、定时质量和手动制品检查。
- [#24](https://github.com/Jack-Lab-at-EIT/yuki-kit/issues/24) 对照 Panta 任务 241 和依赖获取规范，核对受检安装与升级、回退时的 Cargo 和 Actions 引用。下游反向链接随 Panta 接入更新。

仅修订说明，不改 CLI、工作流或依赖。

## 验证与评审

- macOS 上核对 CLI、weekly.yml、Qt 6.12.1 查询、文档链接以及 Panta 的依赖与工作流引用。cargo test-plan 与 cargo verify-changed 确认纯文档范围，跳过代码检查。git diff main --check 通过。
- 文档实施、分领域只读检查与跨任务独立终审的模型和推理强度未知。未发现阻塞问题，Windows 留待对应平台验证。
