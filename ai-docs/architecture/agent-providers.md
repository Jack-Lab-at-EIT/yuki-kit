# Agent 厂商协议

实施记录见[OpenAI](../task/031-agent-responses-codec.md)与[厂商分层](../task/033-agent-providers.md)。

## 运行时与宿主职责

[现有 `Turn`](yuki-agent-core.md) 是单所有者、同步 Rust 状态机：回调只交付事件，工具交接由 `poll` 驱动；它统一限制采样、工具、上下文与截止时间。继续保持该 crate 无第三方依赖。借鉴 [Codex Rust](https://github.com/openai/codex/tree/main/codex-rs) 的运行时、协议和宿主调度分离，不搬 CLI、命令执行、沙箱或补丁应用。

| 所有者 | 边界 |
| --- | --- |
| `yuki-agent-core` | 与提供方无关的 turn、完成判定、工具顺序、预算与取消语义。不读取时钟或网络，由宿主输入单调时间。 |
| `yuki-agent-providers` | OpenAI 和 DeepSeek 的纯协议适配：帧解码、事件归一化与请求/回执编码。依赖指向 `yuki-agent-core`；JSON 依赖留此处，不反向进入 core。不绑定 HTTP、TLS、运行时或系统凭据库。 |
| 产品宿主 | 选择提供方/model/网络端点，取得数据外发许可和凭据，拥有 I/O、调度、资源回收、审计与真实工具。Panta 的工程、Qt/CXX 和数据策略不进入 kit。 |

Panta [任务 213](https://github.com/Jack-Lab-at-EIT/panta/issues/251) 使用此适配器。离线入口只依赖 core。

## 按厂商选择协议

| 模块 | 请求 | 响应 |
| --- | --- | --- |
| `openai` | Responses 流式，关闭存储，首轮使用 none，回答可选 medium | 每次采样独占 Decoder，校验 SSE 和成功终态 |
| `deepseek` | [Chat Completions](https://api-docs.deepseek.com/guides/tool_calls/)，首轮关闭思考，回答可选启用 | deliver 接收完整 JSON，最多 2 MiB，检查唯一选择和完成原因 |

调用方从 `yuki_agent_providers` 引入 `Tool` 与 `Error`，通过对应模块的 `encode` 发送首轮工具定义或一组完整的调用与回执。第二轮只允许回答。`thinking` 仅在有回执时生效，协议层不交付推理内容。宿主选择模型、保管凭据、校验工具参数并限制网络读取。两套协议共用预算检查，领域数据留在宿主。

## OpenAI 流式接口

宿主在每次采样时用 `encode` 编码首轮工具或完整续轮对，用 `Decoder::new` 绑定本地采样。按顺序调用 `push`，成功或失败后停止读取，流结束调用 `eof`。每个请求须以 response.created 开始，支持一个函数或一条单段文本，第二轮文本前可附一个推理项。文本也在终态复核后交付。上限为每次 2 MiB、每帧 256 KiB、16384 个事件、文本 64 KiB、参数 8 KiB、标识 256 字节。宿主继续执行名称、参数与授权校验。

## 事件、标识与终态

每个 HTTP 请求由宿主绑定本地 `ResponseId(turn, round)`，解码器将它与唯一远端 response ID 对应。用 `output_item.added` 登记 item ID、输出序号、函数名及 call ID；delta/done 按 item 关联。item ID 与 call ID 不可互换；回执的 `function_call_output.call_id` 用 call ID。先核对标识、顺序和参数再交给 core。请求禁用并行调用，收到超出本地工具上限即失败，不能依赖远端遵守配置。

- 文本增量只在解码器内累积。第二轮拒绝函数调用，事件 JSON 递归拒绝重复键。参数 delta 有界累积，终条目/最终响应须与已收到字段一致；无 delta 时接受完整参数，不用空 `Part` 伪造登记。完整条目可重复但不得调度两次；冲突或无法关联的语义事件失败。
- 单工具的完整 `Done` 可在完整响应校验后送出，随后才发 `Success`；没有提供方成功终态就不派发工具。仅匹配的 `response.completed` 可成功；`failed`、`incomplete`、提供方错误、冲突和成功前 EOF 以失败结束。旧请求、取消后的帧、重复终态不能改变 turn 或产生第二次工具交接。每次响应只交付一个文本或调用，第二轮可额外接收一个不交付的推理项。
- 帧解析不假设 HTTP 分块等于 SSE 事件或 UTF-8 字符边界。限制未完成帧、单事件字节、累计字节/项、文本与参数；缓冲和解析之前检查相关上限，出错不截断后继续。允许 SSE 心跳注释，未知输出类型不能悄悄丢弃。诊断只提供稳定分类，不携带原始正文、凭据或端点详情。
- 宿主负责读取和超时：即使没有帧也驱动 `poll`。取消令读取停止且丢弃晚帧；适配器不自动重试或续传。完成 UI 终态不代表底层 I/O 或工具资源已经释放。

## 续轮与最小协议

使用显式、可审查的输入续轮：宿主提供已获准的输入、必要指令与有界保留的完整调用/回执对，适配器只负责格式化；不把 `previous_response_id` 或服务端会话当作隐式历史。通用裁减由 core 保留配对，宿主重新检查哪些字段能出站。参数规范化与合法性由宿主决定；适配器保留已登记的协议函数名与 call ID，不将产品工具标识直接写入提供方格式。若模型必须回传额外 reasoning items，该配置不受支持。请求侧可提供 `store:false`，不保证供应方数据不留存。

## 协议验收

| 离线输入 | 必须观察到的结果 |
| --- | --- |
| 文本、合法完整函数、仅 Done/带分块、重复相同项 | 文本有界；同一 call ID 只交接一次，第二轮编码保留同一个 call ID。 |
| 完整调用后断流、冲突参数、错关联、超限、失败/不完整、重复或迟到终态 | 未获成功的响应零派发；整个 turn 终态至多一次；新 turn 不被污染。 |
| 随机切分字节、UTF-8 多字节、CRLF/多行 data、慢消费者、截止时间到达而无帧 | 语义等价；有界或明确失败；取消不等待下一个协议事件。 |
| 合成两轮、旧历史达到上限、本地取消与迟到回执 | 无孤儿回执、无重放、core 不依赖网络。 |

协议依据为[流事件](https://developers.openai.com/api/reference/resources/responses/streaming-events)与[函数调用](https://developers.openai.com/api/docs/guides/function-calling)。kit CI 只使用合成流，产品负责假端点验证。
