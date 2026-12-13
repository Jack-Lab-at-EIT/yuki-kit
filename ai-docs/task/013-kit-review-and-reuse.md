# 013 · 统一评审流程、优化共享库与盘点 Panta

- 状态：done
- 依赖：[012](012-executor-idle-reuse.md)
- 创建 / 更新：2026-12-13 / 2026-12-13

## 目标与范围

先统一[验证与评审](../standards/validation-and-review.md)和 AGENTS.md，再按文件分工。对照 aoidos-kit f375a45 的平台并发、文件操作、变更选择、工程诊断与下载互斥，选择本仓仍有缺口的行为优化和回归测试。保持公开接口、默认依赖与 Panta 调用兼容。只读盘点 Panta 11eb2e6a 的 Rust 通用和 CAE 候选，列出源路径、使用点、拆分边界和验收建议。本次不迁移产品代码。

## 实施与验收

- 主代理负责 tools.rs 和 tests/download.rs，同目标下载共用等待与执行时限，缓存命中免锁，失败保留旧文件。其余分工按 process、test_scope、diagnostics 模块隔离，验证正常、拒绝与清理路径，检查旧实现和说明。
- 检查文档入口、相对链接和索引，执行跨 crate 验证与独立评审。

- 按用户补充要求，用 Rust 进程替身替换 shell 夹具，覆盖 Windows 可运行的诊断和通用进程路径。

## 验证与评审

### 实施结果与来源

参考 [aoidos-kit f375a45](https://github.com/Aoidos-Games/aoidos-kit/tree/f375a453bb2af6452c7469f7a94bc37598c8ad8d/crates)（Apache-2.0，比较基线 edb5323）。参考 `aoidos-platform/src/process.rs` 的退出竞态处理，以及 `aoidos-xtask/src/{test_scope,diagnostics,tools}.rs` 的路径索引、覆盖率统计和下载互斥。`tests/download.rs` 的离线摘要及缓存用例改编自上游同名文件，适配本仓 Project、锁目录和超时规则。诊断替身为本仓 Rust 集成测试。未增加依赖或修改公开签名。

- 进程终止失败后复查退出状态，保留原截止时间语义。文件发布已有无覆盖冲突和源数据保全测试，未迁入重复实现。
- 选测预建成员目录与 target 索引，移除原逐路径扫描。多个包共享 target 时全部选中，未知路径全量回退。覆盖率按最深目录或首个外置 owner 归属一次，拒绝缺失、矛盾或溢出的行数，解析失败保留旧摘要。
- [Panta 接入清单](../architecture/consumer-integration.md#消费端验证范围)记录三项通用能力和三项 CAE 算法。Panta 固定 kit b6f6eaa，使用独立选测和诊断入口。仅检查源代码，没有切换依赖或运行产品测试。

### 本地验证

2026-12-13，kit 根目录，macOS 27.2.1 arm64，Rust 1.100.1。除特别说明外命令退出码均为 0。

| 命令 | 结果 |
| --- | --- |
| `cargo test-plan`、`cargo verify-changed`、`cargo quality` | 选中三个包和 hooks。初次集成的格式、借用和 Clippy 问题已修复。最终格式、分层、Clippy、默认及全 feature 测试、hooks 构建通过。 |
| `cargo ub-check` | nightly-2026-11-19，xtask 库 31 项、平台库 21 项和崩溃集成 1 项通过。平台阶段关闭隔离，真实子进程另由宿主测试。 |
| `cargo dependency-audit` | 沙箱外取得公告库锁，cargo-deny 0.22.3 的四项检查通过，许可允许列表有未使用项警告。 |
| `cargo coverage` | 全 feature 行覆盖率 3410/4369（78.0%），低于 85% 报告基线。 |
| `cargo check --locked --workspace --all-features --tests --target x86_64-pc-windows-msvc --target x86_64-unknown-linux-gnu` | 两个目标编译检查通过，未在 Windows 或 Linux 实机执行。 |

### 评审

按模块由 gpt-6-luna（high）并行实施，gpt-6.1-terra（medium）分平台与下载、工程工具、文档三个领域只读检查。按反馈补充进程回收与下载等待测试，限制锁等待时间，修正共享 target 漏检 hooks、覆盖率归属和单模块非平凡变更的分领域检查要求。进程竞态用失败后状态模拟，未强制复现操作系统调度时序。

gpt-6.2-sol（medium）独立终审核对实现、测试、配置和文档。按反馈用全体生产入口判断共享文件，拒绝与下载锁目录同名的新目标，直接运行进程夹具时允许没有模式。下载复查使用确定性的锁前发布状态，另测真实锁冲突和超时。与 014 一起复验，未新增 shell 测试脚本。
