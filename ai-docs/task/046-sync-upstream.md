# 046 · 同步上游 Windows 诊断测试修订

- 状态：done
- 依赖：[044](044-upstream-kit.md)
- 创建 / 更新：2026-12-18 / 2026-12-18

## 目标与范围

同步 Yuki-Nagori/yuki-kit 的 main 到 e286e61151b27d71b84fc888aee8e7a72a40de90。核对 Cargo、共享 Actions 和消费者示例使用同一来源。

## 实施与验收

核对相对 d75a447 的上游差异、锁文件与工作流，验证默认与全 feature CLI、Miri 和依赖审计。历史任务保留实施时的提交。

## 验证与评审

2026-12-18，仓库根目录，macOS aarch64，Rust 1.100.1。通过 gh 核实上游 main，差异仅涉及 Windows 诊断测试按路径比较 RUSTUP_HOME 和任务记录。生产代码与三份 Actions 均未变化。

- Cargo metadata 与锁文件仅更新 yuki-xtask 和间接依赖 yuki-platform 的 Git 修订。无新增依赖或兼容分支。
- `cargo test-plan` 选择完整工作区，`cargo verify-changed`、`cargo quality`、`cargo dependency-audit`、两份工作流的 `actionlint` 通过。未运行 Windows 或托管 CI。
- `cargo ub-check` 在 nightly-2026-11-19 下 40 项通过。相对链接、锚点、活动版本和差异空白核对通过。
- gpt-6.1-terra（medium）检查来源、工作流和文档，gpt-6.2-sol（medium）独立终审完整变更。均确认上游版本一致，未发现同步问题。网格测试复核见[网格优化记录](045-mesh-performance.md)。
