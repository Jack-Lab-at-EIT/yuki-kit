# 025 · 离线 Agent 运行时

- 状态：done
- 依赖：[022](022-layered-ci.md)
- 创建 / 更新：2026-12-14 / 2026-12-14

## 目标与范围

按 [#18](https://github.com/Jack-Lab-at-EIT/yuki-kit/issues/18) 在 crates/yuki-agent-core 新建独立第一层库，首版无网络依赖，按需选用通用依赖。首个消费者为 Panta，授权、执行和资源回收归宿主。本仓维护事件状态机、预算、上下文和工作区检查。

## 实施与验收

- [x] 用假模型和假宿主验证逐帧问答、串行续轮、关联去重、失败不派发、停止和单终态。
- [x] 验证累积预算、成对裁剪、慢消费者和迟到回执。
- [x] 核对分层、选测、独立构建和工作区检查。

## 验证与评审

2026-12-14 在仓库根目录，aarch64-apple-darwin，Rust 1.100.1。下列检查最终均退出 0。

- `cargo test-plan` 选择全部五个包，CLI 用例另验证仅改核心库时只选该包。初次检查发现测试中的冗余模式匹配，修复并补强假宿主后重跑 `cargo verify-changed`、`cargo quality` 通过。
- `cargo build --locked -p yuki-agent-core`、`cargo test --locked -p yuki-agent-core`（13 项）、`cargo tree --locked -p yuki-agent-core -e features`。当前无外部依赖，分层允许按需选择通用依赖，未增加运行时、网络或产品依赖。
- `cargo ub-check` 通过，测试补充后以仓库 Miri sysroot 运行 `cargo +nightly-2026-11-19 miri test --locked -p yuki-agent-core --lib`，13 项通过。依赖库锁文件在沙箱中只读，授权重跑 `cargo dependency-audit` 通过，仅有未用许可证允许项警告。
- 实施子代理 gpt-6-luna（medium）编写初版逐帧测试。分领域代理 gpt-6.1-terra（medium）分别检查状态机与预算、测试与依赖选测及文档，未发现需修复项。未运行 Windows、Linux 或下游 Panta，真实模型和工具由后续接入验证。
- 终审 gpt-6.2-sol（medium）只读检查全部 16 个文件，未发现运行时缺陷。前序检查覆盖相同范围，漏检跨轮工具计数、同响应错误调用键两项回归风险。采纳并补充测试，行为与契约未变。复跑独立测试、选测、完整质量和核心库 Miri 均通过。严格 rustdoc、仓内链接与 `git diff HEAD --check` 通过。无旧实现或兼容配置待清理。
