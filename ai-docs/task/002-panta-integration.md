# 002 · Panta 切换至 kit 的平台库

- 状态：planned
- 依赖：[001 · 建立工作区并迁入平台库](001-workspace-and-platform.md)
- 创建 / 更新：2026-12-11 / 2026-12-11

## 目标与范围

Panta 消费已通过验证的 kit 提交，平台库由 kit 统一维护。开始时在 Panta 的任务索引登记对应实施任务，并核对 [接入与版本策略](../architecture/consumer-integration.md)。

## 实施与验收

- [ ] 核对 kit 目标提交与当前 Panta 副本的差异，保留交接期间的修复。修改 Panta 根清单和 `Cargo.lock`，移除原成员和目录。从没有相邻 checkout 的环境确认能用锁定 Git 来源构建，并核对六个直接消费者的 feature。
- [ ] 调整 `crates/launcher/build.rs` 的源码监听和 native 构建输入。验证更新锁定提交后的增量构建，确认 Rust FFI staticlib 及相应 native 产物更新。
- [ ] 更新 Panta 的 Rust 分层、`tests/src/test_scope.rs` 及选择器测试、format/lint 路由、Windows CI、Miri 和覆盖率入口。外部包退出 workspace 后，将依赖来源及版本变更保留为原有消费者与 native 检查的保守触发条件。核对平台库自身的测试责任与适用的 Miri／覆盖率检查已在 kit 承接，Panta 统计口径同步调整。
- [ ] 验证 Panta 的构建、项目及 VTK 路径行为、工程文件发布、启动退出和崩溃调用链。切换完成后源码只有 kit 一份，工作区测试能运行，相关索引和架构文档均指向新的所有者。

## 验证与评审

下列命令在接入实施时从 Panta 根目录运行。

| 环境与命令 | 结果 |
| --- | --- |
| `cargo tree --locked`、依赖来源及 feature 核对 | 待实施 |
| `cargo test-plan`、`cargo verify-changed` | 待实施 |
| `cargo build --locked` 的干净构建与更新 `rev` 后的增量构建 | 待实施 |
| Panta CI 和适用的原生集成测试 | 待实施 |

评审关注 Git 依赖可获取性、锁文件、native 产物刷新和验证迁移。回退范围见 [Panta 接入与版本策略](../architecture/consumer-integration.md)。
