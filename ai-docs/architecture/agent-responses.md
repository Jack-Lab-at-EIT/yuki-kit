# Agent 运行时下一阶段：Responses 协议适配

状态：设计提案，未实现。实施与验收见[任务 031](../task/031-agent-responses-codec.md)。

## 从离线内核扩展，不替换内核

[现有 `Turn`](yuki-agent-core.md) 是单所有者、同步 Rust 状态机：回调只交付事件，工具交接由 `poll` 驱动；它统一限制采样、工具、上下文与截止时间。继续保持该 crate 无第三方依赖。借鉴 [Codex Rust](https://github.com/openai/codex/tree/main/codex-rs) 的运行时、协议和宿主调度分离，不搬 CLI、命令执行、沙箱或补丁应用。

| 所有者 | 边界 |
| --- | --- |
| `yuki-agent-core` | 与提供方无关的 turn、完成判定、工具顺序、预算与取消语义。不读取时钟或网络，由宿主输入单调时间。 |
| 规划 `yuki-agent-responses` | 纯 Rust、可单测的 Responses 适配：帧解码、事件归一化与请求/回执编码。依赖指向 `yuki-agent-core`；JSON 依赖留此处，不反向进入 core。不绑定 HTTP、TLS、运行时或系统凭据库。 |
| 产品宿主 | 选择提供方/model/网络端点，取得数据外发许可和凭据，拥有 I/O、调度、资源回收、审计与真实工具。Panta 的工程、Qt/CXX 和数据策略不进入 kit。 |

Panta task 213 是首个明确消费者。先用合成夹具验证纯接口；只有协议依赖确需与 core 隔离且消费者接入可验证时才落新 crate，不预建 `agent-*` workspace，也不引入全提供方 trait。现有离线入口不启用该适配器。

## 事件、标识与终态

每个 HTTP 请求由宿主绑定本地 `ResponseId(turn, round)`，解码器将它与唯一远端 response ID 对应。用 `output_item.added` 登记 item ID、输出序号、函数名及 call ID；delta/done 按 item 关联。item ID 与 call ID 不可互换；回执的 `function_call_output.call_id` 用 call ID。先核对标识、顺序和参数再交给 core。首版请求禁用并行调用，收到超出本地工具上限即失败，不能依赖远端遵守配置。

- 文本增量可送进 core，仍是草稿。参数 delta 有界累积，终条目/最终响应须与已收到字段一致；无 delta 时接受完整参数，不用空 `Part` 伪造登记。完整条目可重复但不得调度两次；冲突或无法关联的语义事件失败。
- 单工具的完整 `Done` 可在完整响应校验后送出，随后才发 `Success`；没有提供方成功终态就不派发工具。仅匹配的 `response.completed` 可成功；`failed`、`incomplete`、提供方错误、冲突和成功前 EOF 以失败结束。旧请求、取消后的帧、重复终态不能改变 turn 或产生第二次工具交接。扫描后续多工具场景时保留首次登记顺序，不按 delta 到达顺序；首版不为此改 core API。
- 帧解析不假设 HTTP 分块等于 SSE 事件或 UTF-8 字符边界。限制未完成帧、单事件字节、累计字节/项、文本与参数；缓冲和解析之前检查相关上限，出错不截断后继续。允许明确与首版语义无关的事件（例如心跳），未知输出类型不能悄悄丢弃。诊断只提供稳定分类，不携带原始正文、凭据或端点详情。
- 宿主负责读取和超时：即使没有帧也驱动 `poll`。取消令读取停止且丢弃晚帧；适配器不自动重试或续传。完成 UI 终态不代表底层 I/O 或工具资源已经释放。

## 续轮与最小协议

首版用显式、可审查的输入续轮：宿主提供已获准的输入、必要指令与有界保留的完整调用/回执对，适配器只负责格式化；不把 `previous_response_id` 或服务端会话当作隐式历史。通用裁减由 core 保留配对，宿主重新检查哪些字段能出站。参数规范化与合法性由宿主决定；适配器保留已登记的协议函数名与 call ID，不将产品工具标识直接写入提供方格式。若模型必须回传额外 reasoning items，首版不启用该 profile；未来需另议类型、预算和授权，不能丢了必要项仍装作兼容。请求侧可提供 `store:false`，不保证供应方数据不留存。

## 验收与演进

| 离线输入 | 必须观察到的结果 |
| --- | --- |
| 文本、合法完整函数、仅 Done/带分块、重复相同项 | 文本有界；同一 call ID 只交接一次，第二轮编码保留同一个 call ID。 |
| 完整调用后断流、冲突参数、错关联、超限、失败/不完整、重复或迟到终态 | 未获成功的响应零派发；整个 turn 终态至多一次；新 turn 不被污染。 |
| 随机切分字节、UTF-8 多字节、CRLF/多行 data、慢消费者、截止时间到达而无帧 | 语义等价；有界或明确失败；取消不等待下一个协议事件。 |
| 合成两轮、旧历史达到上限、本地取消与迟到回执 | 无孤儿回执、无重放、core 不依赖网络。 |

先审阅 [官方流事件](https://developers.openai.com/api/reference/resources/responses/streaming-events) 与 [函数调用](https://developers.openai.com/api/docs/guides/function-calling)，用合成记录冻结受支持子集；再由 Panta 假端点验证完整调用链。常规 kit CI 不调用远程服务。多提供方、并行工具、持久会话、远程内置工具、MCP、写入审批和后台作业均不属于这个阶段。
