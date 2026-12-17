# 031 · Agent Responses 纯协议适配

- 状态：done
- 依赖：[025](025-agent-core.md)
- 创建 / 更新：2026-12-15 / 2026-12-15

## 目标与范围

保持离线 core 的依赖和行为，验证适配器能在无网络环境把 Responses 流转换成同一个 turn 的事件，并编码明确的工具续轮。方案见[架构设计](https://github.com/Jack-Lab-at-EIT/yuki-kit/blob/f033bb0848ab08259d03510cb356a28f9a445efa/ai-docs/architecture/agent-providers.md)。

## 实施与验收

- [x] 合成帧加密钥无关的离线夹具，验证成功门槛、完整性、调用关联、重复/迟到、断流及各项预算。保留离线 core 测试，不新增其依赖。
- [x] 确认适配器依赖边之后再创建独立 crate；登记分层、选测与 CI 并保持无运行时和网络依赖。接口限制在首个真实消费者所需子集。

## 验证与评审

- 设计阶段仅核对离线状态机与协议，未连接模型。
- 跨仓终审明确线上函数名与产品工具标识不可混用，补充仅回答的第二轮与别名错配反例；Markdown 相对链接和暂存 diff 检查通过。

2026-12-15 实施基于 #38 引用的设计快照。已核对官方事件与调用回执，验证 Turn 的 Sample、Done、Success 与 Pair 足够承接两轮，无须更改 core。协议库单独隔离 JSON 依赖，见[分层](../standards/layering.md)。未引入兼容分支、重试或产品依赖。

- macOS 通过 cargo hooks install、cargo metadata --offline、cargo tree --offline、cargo test-plan 和 cargo verify-changed（全工作区）。协议库离线 14 项通过。未运行本地 Miri 或真实模型。
- 分工覆盖事件关联、请求编码、选测与分层。主代理完成帧边界与两轮验证。独立行为检查发现重复键掩盖失败及续轮仍可交接工具，分层评审同时指出重复键和文档歧义。现递归拒绝重复键，第二轮只接受文本，补充完整项后断流与失败回归，复验通过。独立终审覆盖 20 个文件，无新增阻断。模型和推理强度未知。
