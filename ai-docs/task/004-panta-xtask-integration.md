# 004 · Panta 接入 yuki-xtask

- 状态：planned
- 依赖：[002 · Panta 切换至 kit 的平台库](002-panta-integration.md)、[003 · 建立 yuki-xtask 工程工具库](003-yuki-xtask.md)
- 创建 / 更新：2026-12-11 / 2026-12-11

## 目标与范围

先完成 kit 库和验证，再优化 Panta。用同一份 Cargo 元数据实现支撑 Rust 分层与增量选测，由 `panta-tests` 保留入口和产品策略。实施前在 Panta 任务索引登记对应任务。 [工具库契约](../architecture/xtask.md) · [版本策略](../architecture/consumer-integration.md)

## 实施与验收

- [ ] 在 Panta 中锁定含 `yuki-xtask` 的 kit 提交并更新 `Cargo.lock`。`panta-tests` 是工具库的直接消费者。核对 `yuki-platform` 与 `yuki-xtask` 指向同一已验证 kit 提交，launcher、FFI 和产品运行时依赖图中无 `yuki-xtask`。
- [ ] 用 kit 库替换 `tests/src/layering.rs` 和 `tests/src/test_scope.rs` 中重复的元数据解析及通用图逻辑。以 Panta 的规则表、路径分类和 native 标签完成装配，清理旧实现。遇到未知路径及公共构建输入时维持相应的保守回退。
- [ ] 保留现有分层失败用例，覆盖重命名后的真实包名、未登记的外部 `panta-*` 依赖、build/dev 依赖和领域 crate 的 CXX 禁止规则。
- [ ] 用已有选择器用例和 CI 输入对照切换前后输出。覆盖普通 Rust 改动、公共构建输入、native 头文件、QML、未知路径，以及本地无变化和 CI 空输入。保留 Rust L1/L2、CTest labels、lint/format 路由和 GitHub Actions 输出字段。
- [ ] 核对 `cargo lint layering`、`cargo test-plan` 与 `cargo verify-changed` 的成功及失败结果，验证 `panta-build` 的构建调用链。回退时一起恢复 Panta 清单、锁文件和移交的实现。

## 验证与评审

| 环境与命令 | 结果 |
| --- | --- |
| Panta 根目录 `cargo test --locked -p panta-tests --bin panta-tests` | 待实施 |
| Panta 根目录 `cargo lint layering`、`cargo test-plan`、`cargo test-plan --ci`、`cargo verify-changed` | 待实施 |
| 锁定依赖树及 Panta CI 路由对照 | 待实施 |

评审重点为选测范围、外部依赖识别、工作区依赖升级触发和原生检查覆盖。
