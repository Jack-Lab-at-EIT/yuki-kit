# CI 与质量入口

CI 和 hooks 以 Aoidos Kit 为基线。[上游工作流](https://github.com/Aoidos-Games/aoidos-kit/tree/edb53237fc60f67ba0da9379fedc6a7263407fe6/.github/workflows)

- PR 和 `main` 的代码变更运行格式、Rust 分层、Clippy、hooks 编译、依赖审计、Linux/Windows/macOS 单元与文档测试，以及 Linux Miri。
- 定时诊断和手动触发运行三平台完整质量检查，并在 Linux 上运行 Miri 和依赖审计。定时表达式与 Aoidos 一致，为 UTC 每月 1 日和 15 日 17:33，对应北京时间每月 2 日和 16 日 01:33。
- 日常先用 `cargo test-plan` 看影响范围，再用 `cargo verify-changed` 用全 feature 检查受影响包。根清单、锁文件及无法分类的路径按工具的保守策略扩大范围。完整验证运行 `cargo quality`，依赖审计运行 `cargo dependency-audit`。
- 平台能力以目标系统实际运行结果为准。跨编译记录为编译证据。Miri 记录解释执行覆盖的用例和隔离设置。
