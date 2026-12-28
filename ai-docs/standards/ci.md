# CI 与质量入口

[CI](../../.github/workflows/ci.yml) 仅在 PR 上自动运行常规检查，使用 Ubuntu 24.04，推送到 main 不重复触发，纯 Markdown 或根目录 LICENSE 变更跳过。scope 只恢复 check 发布的 ci-workspace 依赖缓存。PR 在合并提交上运行 `cargo test-plan --ci --base <base-sha>`，基线无效时失败。[每周诊断](../../.github/workflows/weekly.yml) 使用 `--ci --force-full`。

- check 执行格式、分层、hooks 和 Linux 依赖审计。Clippy 对计划并集逐包运行。每个宿主只启动一个检查作业，复用工具链、编译目录和缓存。Clippy 失败仍执行测试。先逐包验证 L1，再逐包验证 L2，同层单包失败后继续其余包，最终保留失败状态。同一宿主仅当 L1 成功或确实为空时才运行非空 L2，其他平台独立执行。格式、分层、hooks 或审计失败时该宿主提前退出。每个宿主的合并作业限时 60 分钟。Linux Miri 使用上游 `CiPolicy`，按受影响包与五个计算库的交集决定是否运行。`miri_packages` 按登记顺序输出空格分隔的库名，一个 Linux 作业内并发执行各库，最多五个并发任务。工具链检查与 sysroot 准备分别由上游锁串行保护，共用同一份 sysroot。按包收集输出，任一库失败则整个作业失败。仅改 `xtask` 时跳过 Miri。公共输入、空差异和强制全量覆盖五个计算库。
- `cae-bench` 依赖五个计算库，受影响时作为消费者参与测试。Miri 仅运行选中包与五个计算库的交集。PR 使用 `--quick --isolated`，每周运行全量 Miri。CI 测试使用固定上游的 rust-sccache Action。性能数值在本地优化构建中采集。
- 每周一 UTC 02:33（北京时间 10:33）和默认手动运行时，三平台分别执行上述格式、分层、hooks 和全量逐包检查和测试，覆盖 Ubuntu 24.04、Windows 2025 和 macOS 26。手动选择 `native-assets` 时仅验证 LLVM 和 Qt 制品。
- 本地先运行 `cargo test-plan` 与 `cargo verify-changed`。完整验证运行 `cargo quality`、`cargo ub-check` 和 `cargo dependency-audit`。交叉编译只作为编译证据。

## 跨仓复用

消费者先检出自己的工作区，用 `Yuki-Nagori/yuki-kit/.github/actions/<name>@<完整提交 SHA>` 固定版本。缓存属于调用仓库。只允许 main 的 push、schedule、workflow_dispatch 成功作业保存，精确命中时跳过上传。

| Action | 契约 |
| --- | --- |
| [project-toolchain](https://github.com/Yuki-Nagori/yuki-kit/blob/062d71e5af5fd088141829ed5a54e9a0571c85ff/.github/actions/project-toolchain/action.yml) | 恢复 Cargo 下载并安装调用仓锁定的最小工具链。components 可传逗号列表或 all。compiler-cache 默认关闭。独立管理下载时传 restore-downloads=false。 |
| [rust-deps-cache](https://github.com/Yuki-Nagori/yuki-kit/blob/062d71e5af5fd088141829ed5a54e9a0571c85ff/.github/actions/rust-deps-cache/action.yml) | 按 profile 恢复第三方编译结果。保存用 mode=save 并回传 cache-hit，先清理工作区包。每个宿主只由 check 保存下载，传 save-downloads=true 和工具链步骤的 download-cache-hit 作为 downloads-hit。每个宿主仅在全部检查通过后保存一次 ci-workspace。 |
| [rust-sccache](https://github.com/Yuki-Nagori/yuki-kit/blob/062d71e5af5fd088141829ed5a54e9a0571c85ff/.github/actions/rust-sccache/action.yml) | 为测试编译恢复与保存 Rust 编译缓存快照。 |
| [cargo-tool-cache](https://github.com/Yuki-Nagori/yuki-kit/blob/062d71e5af5fd088141829ed5a54e9a0571c85ff/.github/actions/cargo-tool-cache/action.yml) | 按 tool 独立缓存安装成品。使用 kit 托管版本，或由消费者同时指定 lock-file 和 version-constant。保存时传 mode=save 和恢复步骤的 cache-hit。 |
| [path-cache](https://github.com/Yuki-Nagori/yuki-kit/blob/062d71e5af5fd088141829ed5a54e9a0571c85ff/.github/actions/path-cache/action.yml) | 用 `cargo provision --miri --cache-info` 返回的键和相对路径缓存隔离工具链。 |
