# 032 · 系统凭据管理

- 状态：done
- 依赖：[031](031-agent-responses-codec.md)
- 创建 / 更新：2026-12-15 / 2026-12-15

## 目标与范围

以 [yuki-platform](https://github.com/Jack-Lab-at-EIT/yuki-kit/blob/f033bb0848ab08259d03510cb356a28f9a445efa/ai-docs/architecture/yuki-platform.md) 的可选功能隔离平台差异，遵循[分层规则](../standards/layering.md)。不保存文件、不读取用户真实密钥、不在诊断中传出凭据或后端消息。同步去掉 Agent 架构文档的时间性措辞。

## 实施与验收

本地用注入后端验证无效标识、缺失、拒绝和成功。CI 在隔离运行器创建临时条目，读后删除。默认构建保持零必选依赖。

按用户意见采用 keyring-core 1.1.0 和独立平台后端，移除 keyring v1 兼容入口。macOS 使用 apple-native-keyring-store 的 keychain，Windows 使用 windows-native-keyring-store，Linux 使用 zbus-secret-service-keyring-store 的 crypto-rust。均为 credentials 可选依赖，按 Apache-2.0 使用。条目直接绑定系统存储，避免覆盖宿主默认库。

## 验证与评审

- macOS 通过 cargo test-plan、cargo verify-changed、全特性 Clippy、cargo test -p yuki-platform --all-features --locked --lib（62 通过，3 忽略）。默认依赖树只有本库。真实临时凭据用例仅在独立 CI 宿主运行。
- 只读检查覆盖平台行为、依赖及 CI，限制账户分隔符并清除测试断言泄露风险。终审发现同范围漏检的 YAML 尾冒号，命令加引号后 Ruby YAML 解析和完整独立复核通过。模型及推理强度未知。
- 首次 CI 发现 Linux zbus 的跨目标依赖引入两套 Windows 绑定，锁定 async-signal 0.2.14 与 polling 3.11.0，同用 windows-sys 0.61.2。更新至统一绑定时解除锁定。按用户要求增加设置及删除，CI 验证新建、覆盖、读取和删除。cargo dependency-audit 复验通过。
