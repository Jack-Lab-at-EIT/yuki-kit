# 034 · 会话前缀、缓存统计与模型推理强度

- 状态：done
- 依赖：[033](033-agent-providers.md)
- 创建 / 更新：2026-12-15 / 2026-12-15

## 目标与范围

按用户要求，连续问答默认复用同一会话已授权的近期上下文。协议库追加有界的完整问答，历史回答作为用户消息中的引用文本，复核稳定前缀，报告提供方的实际用量，按模型原生档位控制两轮推理，无关闭档。上下文授权、保留和裁减由宿主负责。见[厂商协议](https://github.com/Jack-Lab-at-EIT/yuki-kit/blob/f033bb0848ab08259d03510cb356a28f9a445efa/ai-docs/architecture/agent-providers.md)。

## 实施与验收

工具续轮处理 OpenAI 的有界加密推理项与 DeepSeek 附带正文的调用，统计校验覆盖异常值，预算包含引用开销。参考 Codex 的会话路由键与跨轮测试，增加可选 OpenAI 缓存键及两次采样用量合计。

验证首轮与续轮、历史前缀、超限、推理默认值及不支持的档位、缓存缺失和零命中。移除布尔开关，保留调用和回执的独立关联。真实命中取决于提供方，测试不联网。

## 验证与评审

- 对照 Codex [会话键](https://github.com/openai/codex/blob/f03392deb3fbe16306b951378896e81e5c55b6e4/codex-rs/core/tests/suite/prompt_cache_key.rs)、[历史配对](https://github.com/openai/codex/blob/f03392deb3fbe16306b951378896e81e5c55b6e4/codex-rs/core/src/context_manager/history.rs#L1423-L1432)和[轮次用量](https://github.com/openai/codex/blob/f03392deb3fbe16306b951378896e81e5c55b6e4/codex-rs/core/src/state/turn_token_usage.rs)。首轮与工具续轮的工具定义不同，仅保证未裁剪的问答前缀及宿主指定的键保持一致。
- 协议和边界分项检查发现首轮推理项丢失、附带说明的工具调用被拒绝以及预算与异常计数覆盖不足。分别修复，复核完整调用身份、密文缺失、引用转义和缓存值范围。独立终审覆盖 13 个文件，无新增阻断。子代理模型和推理强度未知。
- macOS 运行 cargo test-plan、cargo verify-changed（33 项协议测试）、cargo dependency-audit 和 git diff HEAD --check 通过。已有重复依赖警告，依赖和锁文件无变化。未连接真实模型，未测线上缓存命中。
