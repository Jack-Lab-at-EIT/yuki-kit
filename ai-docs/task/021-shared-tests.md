# 021 · 承接 Panta 的进程和文件校验测试

- 状态：done
- 依赖：[018](018-section-memory.md)
- 创建 / 更新：2026-12-14 / 2026-12-14

## 目标与范围

按[测试规范](../standards/testing.md)复用现有夹具，承接 Panta 在 `64e63ace` 的 `crates/panta-build/src/archive.rs` 与 `crates/panta-xtask/src/command.rs` 中的共用断言。验证进程输入隔离、超时、命令成功及失败输出、文件摘要和读取失败。补充路径经过目录链接时的边界检查。不改公开接口、产品缓存布局或网格算法。

## 验收

子进程即使获配非空输入也应立即读到 EOF。透传和捕获模式保留各自的状态和输出。校验已知文件摘要、跨缓冲区读取和缺失文件。已有安装重试与并发、网格精度与拓扑用例继续由原模块负责。

## 验证与评审

- 2026-12-14，仓库根目录，macOS arm64，Cargo 1.100.1。`cargo test-plan` 选中 yuki-platform、yuki-xtask 和 xtask。`cargo verify-changed`、`cargo quality`、`cargo ub-check` 和 `cargo dependency-audit` 通过。真实子进程用例由宿主测试覆盖，不在 Miri 中运行。未在本地运行 Windows 测试。
- `gpt-6.1-terra`（`medium`）指出耗时只能判断能否及时返回。改用进度回调的 PID 额外检查 Unix 超时后的进程回收，复跑 `cargo verify-changed` 和 `cargo quality` 通过。`gpt-6.2-sol`（`medium`）独立复核完整差异，无新增问题。
