# 039 · 区分历史预算裁剪与摘要压缩

- 状态：done
- 依赖：036
- 创建 / 更新：2026-12-16 / 2026-12-16

## 目标与范围

落实 [#49](https://github.com/Jack-Lab-at-EIT/yuki-kit/issues/49)，保留现有调用契约，产品策略由宿主决定。新增 `Conversation::bounded_with_report`，返回可发送副本和不含文本的预算统计。仅复制可保留问答，在原有 N 轮内区分不可重放占位与摘要或裁剪留下的空位。

## 实施与验收

- [x] 复现 96 KiB 上限下 72 → 100 → 76 KiB，区分硬裁剪和摘要。
- [x] 覆盖恰好预算、单条超大、计量溢出、不可重放、自然到期、摘要无收益、取消与重试，保留旧接口和摘要到期规则。

## 验证与评审

- 在 yuki-kit 根目录、macOS arm64、Rust 1.100.1 执行 `cargo test-plan`、`cargo fmt -p yuki-agent-core --check`、`cargo test --locked -p yuki-agent-core`（21 项通过）、`cargo clippy --locked -p yuki-agent-core --all-targets --all-features -- -D warnings`，均退出 0。使用合成计量函数，未连接模型。消费端实际编码由下游验证。
- Kit 根目录，macOS arm64，Rust 1.100.1。集成后重跑 `cargo test-plan`、`cargo verify-changed`、`cargo quality` 和平台库全特性测试，均退出 0。Miri 和依赖审计另由 PR 门禁核验。
- 分域只读评审核对行为、接口、分层、回归和文档。独立终审覆盖完整差异，未发现新增阻塞。实施及评审代理模型与推理强度未知。旧入口与新增接口共享实现，未引入临时兼容层。
