# 042 · 清理共享库中的产品专属信息

- 状态：done
- 依赖：无
- 创建 / 更新：2026-12-17 / 2026-12-17

## 目标与范围

清理具体消费方名称、地址、专用策略和操作清单，保留公共 API、通用测试、基准与上游验收结论。保留原有 GitHub Actions，其他平台的工作流由调用仓维护。见[分层约束](../standards/layering.md)与[接入说明](../architecture/consumer-integration.md)。

## 实施与验收

核对工作树、链接、分层、平台库及工具测试。用工作区成员与依赖来源检查替代具体产品包名前缀。历史提交不改写。

- 两名实施代理（gpt-6-luna，medium）分别整理历史记录和架构、规范、基准。分领域检查（gpt-6.1-terra，medium）指出单独移除特定包名前缀会失去反向依赖检查。已补工作区路径依赖测试，外部来源仍由 cargo-deny 审计。通用分层 API 和已有策略夹具保留。Kit 的分层命令不再按产品包名前缀拦截，注册表包的实际职责由依赖评审核对。
- macOS arm64 本机 `cargo test-plan`、`cargo verify-changed`、`cargo quality` 通过。允许写入公告缓存后 `cargo dependency-audit` 通过，存在重复依赖和未命中许可白名单警告。未改工作流与共享 Action，未在 Windows 或 Linux 上运行。
- 本机 `cargo ub-check`（Miri）通过。最终独立评审（gpt-6.2-sol，medium）复核完整差异、依赖边界与历史记录，修复后无阻塞项。文档链接和差异空白检查通过。
