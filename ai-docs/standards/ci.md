# CI 与质量入口

- [CI](../../.github/workflows/ci.yml) 在 PR 和 `main` 推送时只使用 Ubuntu 24.04。仅修改 Markdown 或根目录 LICENSE 时跳过。格式、分层、Clippy、hooks 编译、依赖审计和 Miri 保留全局检查范围。
- PR 以合并提交的基线为准，运行 `cargo ci-test --base <sha>` 测试受影响包和消费者。公共输入、未知路径和空计划回退全量。基线解析失败会使检查失败。`main` 运行 `cargo ci-test` 全量测试。
- [每周诊断](../../.github/workflows/weekly.yml) 计划每周一 UTC 02:33（北京时间 10:33）运行。定时和默认手动运行复用 CI，覆盖 Ubuntu 24.04、Windows 2025 和 macOS 26 的 `cargo quality`，另在 Linux 上执行 Miri 和依赖审计。手动选择 `native-assets` 时仅验证 LLVM 和 Qt 制品。
- Cargo 下载、第三方编译产物和 cargo-deny 分开缓存。只有 `main` 成功作业可写入，精确命中时跳过对应缓存的准备和上传。
- 日常先用 `cargo test-plan` 看影响范围，再用 `cargo verify-changed` 用全 feature 检查受影响包。根清单、锁文件及无法分类的路径按工具的保守策略扩大范围。完整验证运行 `cargo quality`，依赖审计运行 `cargo dependency-audit`。
- 平台能力以目标系统实际运行结果为准。跨编译记录为编译证据。Miri 记录解释执行覆盖的用例和隔离设置。
