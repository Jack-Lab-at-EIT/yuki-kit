# 023 · Native 分层选测

- 状态：done
- 依赖：[分层 CI](022-layered-ci.md)
- 创建 / 更新：2026-12-14 / 2026-12-14

## 目标与范围

在 yuki-xtask 通过可选 native-test-scope 接收配置后的模块依赖及 CTest 测试分组。产品维护路径、构建图导出、运行时依赖与回退策略。无新增依赖。

## 实施与验收

验证直接模块、消费者、仅测试输入、多标签去重、未知节点与缺失覆盖。检查默认和全 feature，运行质量、UB 和依赖检查。

## 验证与评审

- 2026-12-14，仓库根目录 macOS arm64，仓库锁定 Rust。cargo test-plan 命中 yuki-xtask 和 xtask。cargo verify-changed、cargo quality、cargo check --locked -p yuki-xtask --no-default-features、cargo test -p yuki-xtask --all-features --lib native_test_scope 均通过。修正无效输入用例中误判的合法重复记录。
- 分领域只读检查（两位 gpt-6.1-terra，medium）覆盖接口与依赖、测试工具链与文档，无未决发现。
- Rust 1.100.1，cargo ub-check 通过，cargo dependency-audit 在允许公告缓存写入后通过，仅有未使用许可白名单警告。终审（gpt-6.2-sol，medium）复核完整工作树，无新增发现。下游实际构建图由 Panta 接入验证。
