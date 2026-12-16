# 005 · 统一 Windows 依赖版本

- 状态：done
- 依赖：001
- 创建 / 更新：2026-12-11 / 2026-12-11

## 目标与范围

处理 PR #2。保留 `windows-sys 0.61.2` 和其传递依赖 `windows-link 0.2.1`。升级时核对 rustix、errno 与 Windows 绑定的版本范围。

## 验收

- kit 审计拒绝这两个包的重复版本，其他依赖沿用现有审计规则。对原 PR 的双版本锁文件验证拒绝结果。
- Windows MSVC 目标的全 feature 检查和 kit 的 PR CI 通过。

## 验证记录

- 2026-12-11，kit 根目录，macOS arm64、Rust 1.100.1。工作区全 feature 测试通过 39 项，受控崩溃测试入口依原约定由父测试调用。Windows MSVC 交叉目标的 `yuki-platform` 全 feature、全 target Clippy 通过。
- kit 的 `cargo deny --locked --offline --all-features check` 四项检查通过。对 PR #2 原提交应用同一套审计配置，`bans` 同时报告 `windows-sys` 与 `windows-link` 的重复版本。
- 其余锁定包和原有审计配置保持不变，执行 `cargo deny --locked --offline --all-features check`，安全通告、依赖、许可证和来源检查全部通过。锁文件确认仅有 `windows-sys 0.61.2` 和 `windows-link 0.2.1`。
- 依赖配置的独立复审通过。托管 macOS、Linux、Windows 测试及 Miri、分层、Clippy、审计均通过。 [PR #2](https://github.com/Jack-Lab-at-EIT/yuki-kit/pull/2) · [CI](https://github.com/Jack-Lab-at-EIT/yuki-kit/actions/runs/48798964777)
