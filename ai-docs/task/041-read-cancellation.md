# 041 · 分块读取的读后取消契约

- 状态：done
- 依赖：无
- 创建 / 更新：2026-12-16 / 2026-12-16

## 目标与范围

落实 [#51](https://github.com/Jack-Lab-at-EIT/yuki-kit/issues/51)，保留现有调用契约，产品策略由宿主决定。

## 实施与验收

- [x] 新增 `chunked::visit_checked`，与原 `visit` 共用 16 KiB 读取循环。保持原入口只在读前检查。新入口在块交付和 EOF 成功返回前再检查，已有 I/O、计数与长度错误优先。同步[平台契约](https://github.com/Jack-Lab-at-EIT/yuki-kit/blob/f033bb0848ab08259d03510cb356a28f9a445efa/ai-docs/architecture/yuki-platform.md)。
- [x] 通过可控输入覆盖普通 EOF、有界探测、数据块与读取失败时的取消，以及中断重试、严格禁止探测、字节一致性和长短输入。

## 验证与评审

- macOS 运行 `cargo test --locked -p yuki-platform` 默认特性 54 项通过、1 项忽略，追加 `--all-features` 后 67 项通过、3 项忽略，含集成和文档测试。`cargo clippy --locked -p yuki-platform --all-targets --all-features -- -D warnings` 通过。实施代理模型与推理强度未知。
- 分域检查后补充非法字节计数、访问器错误与取消同时发生时的优先级验证。
- Kit 根目录，macOS arm64，Rust 1.100.1。集成后重跑 `cargo test-plan`、`cargo verify-changed`、`cargo quality` 和平台库全特性测试，均退出 0。Miri 和依赖审计另由 PR 门禁核验。
- 分域只读评审核对行为、接口、分层、回归和文档。独立终审覆盖完整差异，未发现新增阻塞。实施及评审代理模型与推理强度未知。旧入口与新增接口共享实现，未引入临时兼容层。
