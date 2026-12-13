# 004 · Panta 接入 yuki-xtask

- 状态：done
- 依赖：[002 · Panta 切换至 kit 的平台库](002-panta-integration.md)、[003 · 建立 yuki-xtask 工程工具库](003-yuki-xtask.md)
- 创建 / 更新：2026-12-11 / 2026-12-11

## 目标与范围

先完成 kit 库和验证，再优化 Panta。用同一份 Cargo 元数据实现支撑 Rust 分层与增量选测，由 `panta-xtask` 保留入口和产品策略；集成任务登记于 Panta 任务 [216](https://github.com/Jack-Lab-at-EIT/panta/blob/main/ai-docs/task/216-yuki-kit-integration.md)。 [工具库契约](../architecture/yuki-xtask.md) · [版本策略](../architecture/consumer-integration.md)

## 实施与验收

- [x] Panta 锁定含 `yuki-xtask` 的 kit 提交并更新 `Cargo.lock`；`yuki-platform` 和 `yuki-xtask` 同指提交 `8d014f296e577864515cb053ecd14af9c5e9622d`，工具只由 `panta-xtask` 消费，不进入 launcher、FFI 或产品运行时依赖图。
- [x] 复用 kit 元数据解析和消费者闭包，Panta 规则表、路径分类、native 标签仍由 `panta-xtask` 装配。原计划中的 `tests/src/...` 已不存在；实现位于 `crates/panta-xtask/src/layering.rs` 和 `crates/panta-xtask/src/test_scope.rs`，旧重复实现已清理。未知路径及公共构建输入保留保守回退。
- [x] 保留分层失败用例，覆盖产品包重命名、未登记外部依赖、build/dev 依赖及领域 crate 的 CXX 限制；回归位于 `crates/panta-xtask`。
- [x] 选择器回归覆盖普通 Rust 改动、公共构建输入、native 头文件、QML、未知路径、本地空变更和 CI 空输入，并保留 Rust L1/L2、CTest labels、lint/format 路由及 Actions 输出字段。
- [x] `cargo lint layering`、`cargo test-plan`、`cargo test-plan --ci` 和 `cargo verify-changed` 已由任务 216 记录验证；`panta-build` 构建调用链与回退范围已核对。

## 验证与评审

| 环境与命令 | 结果 |
| --- | --- |
| Panta 根目录 `cargo test --locked -p panta-xtask --bin panta-xtask` | 通过，55 项通过、3 项按既有条件忽略；工具 Clippy 与 workspace Rust 格式检查通过（Panta 任务 216） |
| Panta 根目录 `cargo lint layering`、`cargo test-plan`、`cargo test-plan --ci`、`cargo verify-changed` | 通过，选测与验证结果见任务 216；最终 `cargo verify-changed` 覆盖格式、Clippy、分层、clang-tidy、cppcheck、qmllint、Rust 测试及 CTest |
| 锁定依赖树及 Panta CI 路由对照 | 通过；kit 两包锁定同一完整 rev，Panta PR #171/#172 及对应 main CI 运行通过：[PR #171](https://github.com/Jack-Lab-at-EIT/panta/actions/runs/48796239697)、[main](https://github.com/Jack-Lab-at-EIT/panta/actions/runs/48797327153)、[PR #172](https://github.com/Jack-Lab-at-EIT/panta/actions/runs/48801919110)、[main](https://github.com/Jack-Lab-at-EIT/panta/actions/runs/48803097633) |

评审重点为选测范围、外部依赖识别、工作区依赖升级触发和原生检查覆盖。
