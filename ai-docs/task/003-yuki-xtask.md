# 003 · 建立 yuki-xtask 工程工具库

- 状态：done
- 依赖：[001 · 建立工作区并迁入平台库](001-workspace-and-platform.md)
- 创建 / 更新：2026-12-11 / 2026-12-11

## 目标与范围

先在 kit 增加 `crates/yuki-xtask/` 库，建立 Cargo 元数据、参数化 Rust 分层和工作区反向依赖闭包。加入 kit 自己的 Cargo 质量入口以接通 Aoidos Kit 的 CI 和 hooks。Panta 的分层检查和选测是首批产品调用点，接入分支由任务 004 完成。 [工具库契约](../architecture/yuki-xtask.md)

## 实施与验收

- [x] 在独立工作区夹具读取锁定 Cargo 元数据，并验证工作区成员、清单、外置 target 源路径与声明依赖。缺失命令、非零退出和不可解析输出产生可诊断的错误。
- [x] 分层校验覆盖依赖重命名、普通及 build/dev 依赖、可选和目标特定声明。区分外部同名包和工作区成员，覆盖调用者指定的共享外部依赖边，以及对未登记外部依赖适用的禁止规则。
- [x] 反向依赖闭包覆盖叶子、传递消费者与可重复到达节点，每个包只出现一次。保留起始包，输出次序稳定。
- [x] kit 自己编译和测试该库。公开 API 与测试夹具独立于 Panta、Qt 和 CMake。依赖及源码来源同步更新工作区清单、锁文件和架构索引。
- [x] 在 kit 的默认分支形成可由 Cargo 获取的提交，记录验证结果及完整 Git 提交，供任务 004 复用。

## 验证与评审

| 环境与命令 | 结果 |
| --- | --- |
| `cargo quality` | macOS arm64、Rust 1.100.1 通过。全 feature 工具库测试 12 项通过 |
| `cargo ub-check` | macOS arm64 的工具库 Miri 11 项通过 |
| `cargo hooks check`、`cargo hooks install`、临时 Git 夹具、`actionlint` | 通过。安装在本仓库生效，验证 hooks 拦截 main 提交、允许工作分支并运行格式检查 |
| `cargo dependency-audit` | 使用 cargo-deny 0.22.3 通过 RustSec、许可、依赖及来源检查 |
| `cargo verify-changed` 和独立 Git 夹具 | 通过。干净工作树为零路径，无效基线退出 128，Rust 文件暂存改名为 Markdown 后仍选中平台库与两个消费者 |
| `cargo coverage` | 全 feature 工作区报告生成成功。macOS 全仓行覆盖率为 51.7%，85% 为报告对照基线 |
| 锁定源码及依赖图核对 | 本地通过；`cargo metadata --locked --no-deps` 确认 `yuki-xtask` 成员及其 `yuki-platform` 依赖，当前默认分支提交 `8d014f296e577864515cb053ecd14af9c5e9622d` 可由 Cargo 获取 |

评审重点为 Cargo 来源识别、分层规则由调用方提供、失败时避免生成空图，以及库的独立构建。

## 实施记录

- 工具库和仓库 CLI 以 Aoidos Kit 提交 `edb53237fc60f67ba0da9379fedc6a7263407fe6` 的 `crates/aoidos-xtask/` 与 `crates/xtask/` 为基线。源仓 `LICENSE` 的版权为 `Copyright 2026 Aoidos Games`，许可为 Apache-2.0。

- 2026-12-11 在 kit 根目录验证增量入口。无效 Git 基线返回错误，暂存区和工作树均纳入比较。重命名按删除和新增分别分类。选中包使用全 feature 运行 Clippy 与测试。
- `yuki-xtask` 已进入默认分支并可由 Panta 锁定。Kit 基线及 main CI 见[run 48745482262](https://github.com/Jack-Lab-at-EIT/yuki-kit/actions/runs/48745482262)、[run 48746624223](https://github.com/Jack-Lab-at-EIT/yuki-kit/actions/runs/48746624223)；最终依赖修复由[PR #2 CI](https://github.com/Jack-Lab-at-EIT/yuki-kit/actions/runs/48799515629)验证。最终提交为 `8d014f296e577864515cb053ecd14af9c5e9622d`。
- 分领域评审与最终独立评审已完成。复验覆盖无效基线、重命名两端、增量可选 feature、共享 Miri 配置及 Aoidos Kit 的 CI/hooks 对照。
- 继续修复评审发现。范围包括 resolved Cargo 图的消费者闭包、默认 feature 零依赖门禁、跨 worktree hooks、可恢复安装锁、子进程截止时间及相对路径规范化。
- 2026-12-11 在 macOS arm64 使用 Rust 1.100.1 复验评审修复。Cargo patch 夹具选中平台库及其两个消费者，移除锁文件时规划失败，默认 feature 激活 `libc` 时分层失败。`cargo quality`、`cargo verify-changed`、`cargo ub-check` 及 Linux/Windows 跨目标 Clippy 通过。
- 临时 Git 仓验证旧配置迁移、关联 worktree 执行共享 hook，以及自定义路径和更高优先级覆盖保护。锁持有者直接退出后可以重取锁。进程夹具验证短截止时间和进程组清理。终审复核了修复。托管 CI 运行结果仍待发布。
- 继续处理复审问题。范围包括旧 hooks 归属核验、嵌套成员文件归属、相对工作区根路径和 Windows SDK 的 `cc` 兼容性。
- 2026-12-11 复审修复验证。嵌套目录按最深成员归属，增量检查同时纳入显式使用该文件的 Cargo target 及其消费者。真实 Cargo 夹具的子包改动选中 `zzz-child` 和 `review-consumer`，覆盖率夹具的 9/10 行记入子包。
- `Project::from_root` 返回 `Result`，相对路径在构造时解析为绝对路径。临时夹具验证相对、绝对项目路径都能启动缓存的审计工具。
- 旧 hooks 迁移只接受与生成二进制一致的普通可执行文件及已知目录内容。相对配置在所有关联 worktree 中核验。临时 Git 夹具验证自定义脚本继续执行、额外 `commit-msg` 会阻止迁移，以及已确认的原生 hooks 可迁移。
- `sdk-discovery` 仍默认关闭。Cargo 依赖树验证 Windows 显式启用才引入 `cc`，macOS 显式启用保持标准库依赖。
- 最终复验通过：`cargo quality`、`cargo verify-changed`、`cargo ub-check`、Linux 和 Windows 跨目标 Clippy、`actionlint`。包含外置共享 target 的选测回归，以及发起安装的 worktree 用符号链接指向托管目录、另一个 worktree 含自定义 hook 的迁移拒绝夹具。
