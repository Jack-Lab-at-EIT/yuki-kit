# 002 · Panta 切换至 kit 的平台库

- 状态：done
- 依赖：[001 · 建立工作区并迁入平台库](001-workspace-and-platform.md)
- 创建 / 更新：2026-12-11 / 2026-12-11

## 目标与范围

Panta 消费已通过验证的 kit 提交，平台库由 kit 统一维护。接入在 Panta 任务 [216](https://github.com/Jack-Lab-at-EIT/panta/blob/main/ai-docs/task/216-yuki-kit-integration.md) 中完成，并核对 [接入与版本策略](../architecture/consumer-integration.md)。

## 实施与验收

- [x] 核对 kit 目标提交与 Panta 副本差异并保留交接修复。Panta 根清单和 `Cargo.lock` 指向锁定 Git 来源并移除本地成员及副本；任务 216 记录构建和消费者验证。
- [x] 调整 launcher 的源码监听和 native 构建输入。任务 216 记录已有 native 构建树切换 Git 来源后的受影响 Rust 重编译及桌面产物刷新。
- [x] 更新 Panta 分层、选测、format/lint 路由、Windows CI、Miri 和覆盖率入口；平台库专用验证归 kit，Panta 保留产品及 native 检查。选测回归及保守触发条件记录在任务 216。
- [x] 验证 Panta 构建、产品行为与集成测试，清理重复源码并同步索引和架构说明。具体结果见任务 216 的验证记录。

## 验证与评审

下列命令在接入实施时从 Panta 根目录运行。

| 环境与命令 | 结果 |
| --- | --- |
| `cargo tree --locked`、依赖来源及 feature 核对 | 通过；Panta 任务 216 记录两项 kit 依赖锁定至同一提交、消费者 feature 保留及 `cargo deny --locked --offline --all-features check` 通过 |
| `cargo test-plan`、`cargo verify-changed` | 通过；任务 216 记录清单/锁文件全量回退、选测回归及 `cargo verify-changed` 执行的格式、lint、测试和 160 项 CTest |
| `cargo build --locked` 的干净构建与更新 `rev` 后的增量构建 | 通过；任务 216 记录已有 native 构建树切换 Git 来源后的受影响 Rust 重编译及桌面产物刷新 |
| Panta CI 和适用的原生集成测试 | 通过；[PR #171 CI](https://github.com/Jack-Lab-at-EIT/panta/actions/runs/48796239697)、[main CI](https://github.com/Jack-Lab-at-EIT/panta/actions/runs/48797327153)、[PR #172 CI](https://github.com/Jack-Lab-at-EIT/panta/actions/runs/48801919110)及[main CI](https://github.com/Jack-Lab-at-EIT/panta/actions/runs/48803097633)通过，包括 Linux 构建和原生测试、Windows 编译器冒烟检查；macOS 本地验证见任务 216 |

评审关注 Git 依赖可获取性、锁文件、native 产物刷新和验证迁移。回退范围见 [Panta 接入与版本策略](../architecture/consumer-integration.md)。
