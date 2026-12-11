# 001 · 建立工作区并迁入平台库

- 状态：in-progress
- 依赖：无
- 创建 / 更新：2026-12-11 / 2026-12-11

## 目标与范围

在 `yuki-kit` 建立 Cargo 工作区，首个基础库为 `yuki-platform`，工程工具按任务 003 接入。迁入 Panta 已有实现与测试，保留平台行为和公开签名。本轮随着平台库建立工作区，并以 Aoidos Kit 为基线接入三平台 CI、nightly 和 Rust Git hooks。仓库协作规则与 Panta 对齐。产品接入由 [002](002-panta-integration.md) 跟进。 [平台契约](../architecture/platform.md) · [分层与依赖](../standards/layering.md)

## 实施与验收

- [x] 从已核对的 Panta 提交迁入 `crates/yuki-platform/`，记录提交和路径，保留适用的许可证及归属。测试临时资源或环境变量中的产品专用命名可改为库名，保留测试行为。
- [x] 新建根 `Cargo.toml`、`Cargo.lock`、工具链配置及三平台 CI。保留包名、版本 `0.1.0`、Rust 2024、MSRV 1.100、三个原有可选 feature 和 `publish = false`。
- [ ] 独立验证 macOS、Linux、Windows 的默认及全 feature 测试。保留路径越界、Windows junction、无覆盖冲突、退出码和崩溃子进程验证。MSVC 与 macOS SDK 探测分别在对应环境验证。
- [ ] 在 kit 承接 Panta 现有平台库的 Miri 用例，记录固定 nightly 与隔离设置。输出独立覆盖率报告，并记录 feature、运行平台和统计口径。
- [ ] Cargo 元数据与 feature 树表明库无产品依赖。首次接入前记录能够从默认分支获取的完整提交及其 CI 结果。

## 验证与评审

下列命令在工作区落地后从 kit 根目录运行。

| 环境与命令 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | 通过（由 `cargo quality` 执行） |
| `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` | macOS arm64 通过，Windows MSVC 和 Linux GNU 的平台库跨目标 Clippy 通过 |
| `cargo quality` 与平台库独立全 feature 测试 | macOS arm64 通过。平台库默认 8 项，全 feature 16 项通过。崩溃子入口由父测试启动。Windows/Linux 运行待 Actions 验证 |
| `cargo ub-check` 与 `cargo llvm-cov --locked -p yuki-platform --all-features --summary-only` | macOS arm64 的平台 Miri 9 项通过。固定 nightly-2026-11-19，平台文件夹具关闭隔离。平台库覆盖率行 76.07%、函数 65.15%，只统计本机编译路径 |
| Cargo 元数据、feature 树及默认分支获取 | 待实施 |

迁入评审须覆盖系统调用的安全前提、测试归属以及三平台证据。

## 实施记录

- 从 Panta 提交 `39b7c40e396db4f4a635a0870ca8685f4d44e3b1` 的 `crates/yuki-platform/` 迁入平台实现及测试。源仓 `LICENSE` 的版权为 `Copyright 2026 Yuki Lu`，许可为 Apache-2.0。
- CI 和 Rust hooks 以 Aoidos Kit 提交 `edb53237fc60f67ba0da9379fedc6a7263407fe6` 的 `.github/`、`.githooks/` 和本地 Cargo 入口为基线。源仓 `LICENSE` 的版权为 `Copyright 2026 Aoidos Games`，许可为 Apache-2.0。
- GitHub 的 `main-lock`（规则 ID 29263006）已启用。用 `gh api` 比较名称、目标、启用状态、作用范围、绕过者和全部规则，与 Panta 的配置一致。

- macOS 通过临时进程组夹具验证超时清理，并通过 `xcrun` 核对 SDK 可用。进程组超时原语来自同一 Aoidos Kit 提交的 `crates/aoidos-platform/src/process.rs`，供工具安装和下载使用。
- 本地验证日期为 2026-12-11，工作目录为 kit 根目录，Rust 1.100.1。GitHub Actions 的三平台运行及可消费提交仍待发布。
- 2026-12-11 修复 Windows SDK 环境读取。用 `cc` 配置完成的命令读取环境变量，保留清单支持的原有版本。当前锁定的 `cc 1.4.6` 与临时工作区更新后的 `cc 1.12.0` 均通过 Windows MSVC 目标的全 feature Clippy。Windows 真机 SDK 探测仍由托管验证接续。
