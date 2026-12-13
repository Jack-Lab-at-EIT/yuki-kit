# 015 · 优化 CI 与每周诊断

- 状态：done
- 依赖：[014](014-cae-mesh-and-shared-primitives.md)
- 创建 / 更新：2026-12-13 / 2026-12-13

## 目标与范围

将 [weekly.yml](../../.github/workflows/weekly.yml) 调整为北京时间每周一 10:33 触发。保留手动调度和并发控制，默认不安装 LLVM 与 Qt 制品。合并后在默认分支手动运行新工作流，核对三个宿主的执行结果。

参考 aoidos-kit f375a45 的复用工作流、精确缓存命中和 PR 选测，以及 Panta 11eb2e6a 的质量工具独立缓存和按消费者选测。主代理负责工作流、文档和集成，按文件分派复合 action 与 Rust 选测入口。PR 与 main 只运行 Linux，全局分层、审计与 Miri 保留。main 全量测试，每周和默认手动诊断运行三平台完整质量检查。PR 遇到未知路径、公共输入或空计划回退全量。仅受信 main 写缓存。

## 验证与评审

本任务的完成状态记录配置实现与本地验收。已核对 UTC cron、手动输入与[CI 说明](../standards/ci.md)。独立终审核对工作流、缓存、Rust 入口和注释，补齐原生制品验证入口链接。

- 仓库根目录，macOS arm64、Rust 1.100.1。依次通过 `cargo test-plan`、`cargo verify-changed`、`cargo quality`、`cargo ub-check`、`cargo dependency-audit`。审计仅报告未匹配的许可允许项。修复初次 Clippy 指出的测试中两处 `expect`。工作流通过 `actionlint`，同步更名及文档链接，移除旧入口。
- 分领域复核选测、缓存、工作流和注释。在临时 Git 仓库中仅改 yuki-xtask，`cargo ci-test --base <tree>` 选中该库与 xtask，另运行该库全 feature 测试。注入失败用例返回 101，无效基线返回 128，未知输入回退全量。
- 复查编译缓存目录。锁定版本将指纹和产物分别放在 `target/debug/build/<包>/<哈希>/fingerprint` 和 `out` 中。临时仓库按包清理四个成员后仅余依赖，离线重建显示第三方依赖为 Fresh。下载缓存由测试作业统一发布。尚未测量跨 runner 缓存提速。
- 发布验证待合并后执行。默认分支手动运行的三平台结果见[每周诊断运行记录](https://github.com/Jack-Lab-at-EIT/yuki-kit/actions/workflows/weekly.yml)，首次计划触发另行核对。
