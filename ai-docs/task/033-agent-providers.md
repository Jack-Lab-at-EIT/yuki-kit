# 033 · 按厂商组织 Agent 协议

- 状态：done
- 依赖：[031](031-agent-responses-codec.md)、[032](032-system-credentials.md)
- 创建 / 更新：2026-12-15 / 2026-12-15

## 目标与范围

按用户要求将 Responses 包改名为 yuki-agent-providers，按 openai 和 deepseek 分模块。共享工具 schema、显式回执与失败分类，产品保留网络、凭据和工程授权。切换 Panta #251 时同步包名及模块路径。遵循[分层](../standards/layering.md)。

## 实施与验收

Panta 审计报告 zbus 链的 zvariant 和 zbus_names 已停止维护，Linux 改用 dbus-secret-service-keyring-store 1.1.0，启用 crypto-rust 和 vendored，仍访问用户 Secret Service，复用三平台临时凭据 CI。

按用户要求提供回答思考选项，仅在带回执的第二轮启用，推理内容不得作为工具或回答交付。验证每个厂商完整调用与文本、断流、冲突、第二轮禁工具。更新选测和 CI，不保留旧包名或转发层。协议库不依赖网络。serde 的 derive 用于非流式强类型字段和重复键检查，三平台一致，按 Apache-2.0 使用。

## 验证与评审

- macOS 已通过 cargo test-plan、cargo verify-changed、cargo dependency-audit 和 22 项协议测试。Linux 采用独立 Secret Service 后端，许可 MIT 或 Apache-2.0，原生依赖由 Cargo 供给。未访问远端模型或真实凭据。
- 分工覆盖 DeepSeek 与 OpenAI 编解码、主代理负责公共入口、迁移、选测与依赖替换。独立检查发现位置数组可伪造 DeepSeek 调用，改用严格对象并补用例，OpenAI 补推理参数与身份复核。独立终审核对 27 个文件，无行为阻断，校正第二轮推理项描述。模型及推理强度未知。
