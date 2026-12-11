# 005 · 统一 Windows 依赖版本

- 状态：done
- 依赖：001
- 创建 / 更新：2026-12-11 / 2026-12-11

## 目标与范围

处理 PR #2。保留 `windows-sys 0.61.2` 和其传递依赖 `windows-link 0.2.1`，使 kit 和 Panta 各自的完整依赖图只解析到这一套版本。kit 的 `rustix`、`errno` 以及 Panta 的 `winapi-util` 仍把 `windows-sys` 的上限限制在 0.61 系列。自动更新保留 0.61.x；这些约束与 Panta 都能统一解析到新版之后，再协调迁移并移除版本范围限制。若安全修复需要更新到该范围之外，手动协调两个仓库迁移。

## 验收

- kit 审计拒绝这两个包的重复版本，其他依赖沿用现有审计规则。对原 PR 的双版本锁文件验证拒绝结果。
- Windows MSVC 目标的全 feature 检查和 kit 的 PR CI 通过。
- 在隔离的 Panta 副本用候选 kit Git 提交更新两个 pin，以 Panta 原有的 deny 配置验证全部依赖，合并前确认审计通过。

## 验证记录

- 2026-12-11，kit 根目录，macOS arm64、Rust 1.100.1。工作区全 feature 测试通过 39 项，受控崩溃测试入口依原约定由父测试调用。Windows MSVC 交叉目标的 `yuki-platform` 全 feature、全 target Clippy 通过。
- kit 的 `cargo deny --locked --offline --all-features check` 四项检查通过。对 PR #2 原提交应用同一套审计配置，`bans` 同时报告 `windows-sys` 与 `windows-link` 的重复版本。
- 在 Panta `8ed9541b` 的隔离副本将两个 kit 依赖切到候选提交 `2a55ff28`。其余锁定包和原有 `deny.toml` 保持一致。用 Panta CI 锁定的 cargo-deny 0.20.2 执行 `--locked --offline --all-features check`，安全通告、依赖、许可证和来源检查全部通过。锁文件确认仅有 `windows-sys 0.61.2` 和 `windows-link 0.2.1`。
- 依赖配置的独立复审通过。托管 macOS、Linux、Windows 测试及 Miri、分层、Clippy、审计均通过。 [PR #2](https://github.com/Jack-Lab-at-EIT/yuki-kit/pull/2) · [CI](https://github.com/Jack-Lab-at-EIT/yuki-kit/actions/runs/48798964777)
