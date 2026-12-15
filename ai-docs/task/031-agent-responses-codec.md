# 031 · Agent Responses 纯协议适配

- 状态：done
- 依赖：[025](025-agent-core.md)
- 创建 / 更新：2026-12-15 / 2026-12-15

## 目标与范围

保持离线 core 的依赖和行为，验证适配器能在无网络环境把 Responses 流转换成同一个 turn 的事件，并编码明确的工具续轮。方案见[架构设计](../architecture/agent-providers.md)。Panta 的[任务 213](https://github.com/Jack-Lab-at-EIT/panta/blob/main/ai-docs/task/213-agent-responses-provider.md)负责真实传输、凭据、数据授权和工程工具。

## 实施与验收

- [x] 合成帧加密钥无关的离线夹具，验证成功门槛、完整性、调用关联、重复/迟到、断流及各项预算。保留离线 core 测试，不新增其依赖。
- [x] 确认适配器依赖边之后再创建独立 crate；登记分层、选测与 CI 并保持无运行时和网络依赖。接口限制在首个真实消费者所需子集。
- 下游 #251 发布后在 Panta 假端点验证首/次请求；确认无回执错配、未授权外发或越权调度后再评估真实服务联调。兼容和范围扩展另行评审。

## 验证与评审

2026-12-15：设计阶段，分别只读核对 kit 的状态机/Responses 官方协议与 Panta 的宿主和授权边界；两侧设计交叉核对事件、标识与职责。只改 Markdown，未接入或运行模型。
- 跨仓终审明确线上函数名与产品工具标识不可混用，补充仅回答的第二轮与别名错配反例；Markdown 相对链接和暂存 diff 检查通过。

2026-12-15 实施基于 #38 引用的设计快照。已核对官方事件与调用回执，验证 Turn 的 Sample、Done、Success 与 Pair 足够承接两轮，无须更改 core。协议库单独隔离 JSON 依赖，见[分层](../standards/layering.md)。未引入兼容分支、重试或产品依赖。

- macOS 通过 cargo hooks install、cargo metadata --offline、cargo tree --offline、cargo test-plan 和 cargo verify-changed（全工作区）。协议库离线 14 项通过。未运行本地 Miri 或真实模型。
- 分工覆盖事件关联、请求编码、选测与分层。主代理完成帧边界与两轮验证。独立行为检查发现重复键掩盖失败及续轮仍可交接工具，分层评审同时指出重复键和文档歧义。现递归拒绝重复键，第二轮只接受文本，补充完整项后断流与失败回归，复验通过。独立终审覆盖 20 个文件，无新增阻断。模型和推理强度未知。
