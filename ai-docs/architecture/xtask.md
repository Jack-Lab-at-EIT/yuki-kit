# 仓库 CLI · xtask

[`xtask`](../../crates/xtask/src/main.rs) 将本仓库的检查策略交给 [上游 yuki-xtask](consumer-integration.md) 执行。[Cargo 别名](../../.cargo/config.toml) 通过锁定的工作区依赖启动 CLI。产品仓可独立选择检查范围、工具和命令名。

## 调度与失败处理

| 入口 | 本仓库的选择 |
| --- | --- |
| `cargo test-plan` | 显示工作树或 `--base <ref>` 对应的包、消费者和 hooks 范围。 |
| `cargo test-plan --ci` | 从标准输入读取逐行路径，或用 `--base <ref>` 只比较基线与 HEAD 的提交树，忽略未提交改动。可用 `--force-full` 强制全量。标准输出可直接追加到 GITHUB_OUTPUT。 |
| `cargo lint clippy --package <pkg> --check`、`cargo test-rust <包名...>` | 按包执行锁定检查，含可选 feature 的包另测全 feature。测试前检查 benches，`test-rust --workspace` 选择全部。 |
| `cargo verify-changed` | 文档变更跳过 Rust 检查。代码变更按计划检查格式、分层、Clippy、全 feature 测试和相关 hooks。 |
| [`cargo ci-test`](../../crates/xtask/src/ci_test.rs) | 默认全量测试。指定 `--base <ref>` 按包及其消费者选测，空计划或无法分类时全量执行。[CI 策略](../standards/ci.md) |
| `cargo quality` | 检查完整工作区，额外运行 `xtask` 的全 feature 测试并构建 hooks。 |
| `cargo provision --miri [--cache-info]` | 准备隔离工具链。指定缓存信息选项时只输出缓存键与相对路径。 |
| `cargo ub-check [--isolated] [--quick] [包名...]` | 使用固定 nightly 运行 Miri。指定库时先验证全部名称并去重，无参数覆盖 `cae-doe`、`cae-fit`、`cae-material`、`cae-mesh`、`cae-post`。[测试范围](../standards/testing.md#ci-与动态检查) |
| `cargo coverage`、`cargo dependency-audit` | 分别选择覆盖率报告基线和本仓库的 [deny.toml](../../deny.toml)。 |

CLI 的 `LAYERING_POLICY` 登记[工作区成员](README.md)及允许的依赖边。新增成员时同步[分层规范](../standards/layering.md)与 CLI。命令参数错误和检查失败都以非零状态退出，顺序执行的检查在失败处停止。

## Git hooks

[kit-git-hook](../../.githooks/hooks.rs) 是同包的独立二进制，按安装后的文件名选择行为。`pre-commit` 阻止直接在 main 提交，`pre-push` 检查格式。`cargo hooks check` 验证构建，`cargo hooks install` 安装到 Git 公共目录。

## 可选制品

在 kit 根目录显式安装当前宿主的固定制品。命令成功后输出安装根，缓存键由版本、宿主和归档清单组成。工具由上游工程库提供。

```sh
cargo run --locked -p xtask --features llvm -- assets llvm
cargo run --locked -p xtask --features qt -- assets qt
```

[每周诊断](../../.github/workflows/weekly.yml)定时运行三平台全量质量检查。只有手动启用 `native-assets` 时，工作流才执行原生制品验收，并通过 `cargo run --locked -q -p xtask --features "llvm,qt" -- assets qt --version` 获取 CMake 精确匹配所需的 Qt 版本。该查询只输出版本，不下载或安装制品。

LLVM tar.xz 默认用 `tar`，Windows NSIS 归档需要 7-Zip 提取载荷。Qt 归档默认用 `cmake -E tar`。用 `--extractor <路径>` 显式指定同类解包器。
