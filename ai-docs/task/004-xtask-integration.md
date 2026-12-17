# 004 · 验证 yuki-xtask 接入

- 状态：done
- 依赖：[002](002-platform-integration.md)、[003](003-yuki-xtask.md)
- 创建 / 更新：2026-12-11 / 2026-12-11

## 目标与范围

复用 Cargo 元数据、分层与依赖闭包能力，验证工具库接入。参见[工具库契约](https://github.com/Jack-Lab-at-EIT/yuki-kit/blob/f033bb0848ab08259d03510cb356a28f9a445efa/ai-docs/architecture/yuki-xtask.md)和[版本策略](../architecture/consumer-integration.md)。

## 实施与验收

- [x] 平台库与工具库锁定至同一提交 `8d014f296e577864515cb053ecd14af9c5e9622d`。
- [x] 验证分层失败、未知路径、公共构建输入和空输入的保守回退。
- [x] 验证 L1/L2 选测、质量路由和原生测试覆盖。

## 验证与评审

接入记录显示工具测试 55 项通过、3 项按既有条件忽略。分层、选测计划、变更验证、Clippy 与格式检查通过，跨平台 CI 路由通过。评审关注选测范围、外部依赖识别和原生检查覆盖。
