//! DeepSeek [Chat Completions](https://api-docs.deepseek.com/guides/tool_calls/)。
//! 使用非流式模式，只保留一次串行工具调用与显式回执。

use crate::{Effort, Error, MAX_ARGUMENTS, MAX_ID, MAX_TEXT, Options, Tool, Usage, request};
use serde::{Deserialize, de::IgnoredAny};
use serde_json::json;
use std::time::Instant;
use yuki_agent_core::{Event, Pair, ResponseId, Turn};

const MAX_BODY: usize = 2 * 1024 * 1024;

/// 首轮只传工具，续轮只传获准的完整调用与回执。宿主负责复核模型、工具和参数授权。
/// 两轮均使用 [DeepSeek 原生推理档位](https://api-docs.deepseek.com/guides/thinking_mode/)。
/// 调用方应显式选择 Low、High 或 Max，通用默认值 Medium 不适用。
/// 续轮不带工具，无需回传推理内容。历史只包含宿主获准的完整问答。
///
/// # Errors
/// 轮次或字段无效返回 [Error::Protocol]，超过请求预算返回 [Error::Limit]。
pub fn encode(
    model: &str,
    input: &str,
    tool: Option<Tool<'_>>,
    pair: Option<&Pair>,
    options: Options<'_>,
) -> Result<Vec<u8>, Error> {
    let function = request::validate(model, input, tool, pair)?;
    encode_request(model, input, function, pair, options)
}

/// 仅对宿主已授权的历史前缀生成摘要，不提供工具或重放工具回执。
/// 调用方必须单独授权本次请求，校验摘要后再替换历史。
///
/// # Errors
/// 空历史或无效字段返回 [Error::Protocol]，超过请求预算返回 [Error::Limit]。
pub fn encode_summary(model: &str, options: Options<'_>) -> Result<Vec<u8>, Error> {
    let input = crate::request::summary_input(model, options)?;
    encode_request(model, input, None, None, options)
}

fn encode_request(
    model: &str,
    input: &str,
    function: Option<serde_json::Value>,
    pair: Option<&Pair>,
    options: Options<'_>,
) -> Result<Vec<u8>, Error> {
    let effort = match options.effort {
        Effort::Low | Effort::High | Effort::Max => options.effort.as_str(),
        Effort::Medium | Effort::XHigh => return Err(Error::Protocol),
    };
    let mut messages = request::messages(input, options.history, pair)?;
    if let Some(pair) = pair {
        let call = &pair.call;
        messages.push(json!({
            "role": "assistant", "content": null,
            "tool_calls": [{"id": call.key.id, "type": "function",
                            "function": {"name": call.name, "arguments": call.args}}]
        }));
        messages.push(json!({"role":"tool", "tool_call_id":call.key.id, "content":pair.receipt}));
    }
    let mut body = json!({
        "model": model,
        "stream": false,
        "thinking": {"type":"enabled"},
        "reasoning_effort": effort,
        "messages": messages,
    });
    if let Some(mut function) = function {
        // 普通 Chat Completions 端点不启用 Beta 严格模式。
        let fields = function.as_object_mut().ok_or(Error::Protocol)?;
        fields.remove("type");
        fields.remove("strict");
        body["tools"] = json!([{"type":"function","function":function}]);
    }
    serde_json::to_vec(&body).map_err(|_| Error::Protocol)
}

// 派发字段使用有类型反序列化，避免重复键被后值静默覆盖。
// flatten 让 serde 仅接受对象，避免位置数组按结构体字段顺序被解释为有效调用。
// 错误响应可以不带 id 和 choices，正常响应要求唯一选项和唯一输出。
#[derive(Deserialize)]
struct Completion {
    id: Option<String>,
    object: Option<String>,
    error: Option<IgnoredAny>,
    choices: Option<[Choice; 1]>,
    usage: Option<PromptUsage>,
    #[serde(flatten)]
    _extra: IgnoredAny,
}

#[derive(Deserialize)]
struct PromptUsage {
    completion_tokens: Option<u64>,
    prompt_tokens: Option<u64>,
    prompt_cache_hit_tokens: Option<u64>,
    #[serde(flatten)]
    _extra: IgnoredAny,
}

#[derive(Deserialize)]
struct Choice {
    index: usize,
    finish_reason: String,
    message: Message,
    #[serde(flatten)]
    _extra: IgnoredAny,
}

#[derive(Deserialize)]
struct Message {
    role: String,
    #[serde(deserialize_with = "Option::deserialize")]
    content: Option<String>,
    reasoning_content: Option<String>,
    refusal: Option<IgnoredAny>,
    server_tool_calls: Option<IgnoredAny>,
    tool_calls: Option<[Call; 1]>,
    #[serde(flatten)]
    _extra: IgnoredAny,
}

#[derive(Deserialize)]
struct Call {
    id: String,
    r#type: String,
    function: Function,
    #[serde(flatten)]
    _extra: IgnoredAny,
}

#[derive(Deserialize)]
struct Function {
    name: String,
    arguments: String,
    #[serde(flatten)]
    _extra: IgnoredAny,
}

fn validate_id(id: &str) -> Result<(), Error> {
    if id.len() > MAX_ID {
        return Err(Error::Limit);
    }
    if id.is_empty() || id.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(Error::Protocol);
    }
    Ok(())
}

impl Completion {
    fn output(&self, round: usize) -> Result<Event<'_>, Error> {
        if self.error.is_some() {
            return Err(Error::Provider);
        }
        validate_id(self.id.as_deref().ok_or(Error::Protocol)?)?;
        let [choice] = self.choices.as_ref().ok_or(Error::Protocol)?;
        let message = &choice.message;
        if self.object.as_deref() != Some("chat.completion")
            || choice.index != 0
            || message.role != "assistant"
            || message.server_tool_calls.is_some()
        {
            return Err(Error::Protocol);
        }
        let text = message.content.as_deref().unwrap_or_default();
        let reasoning = message.reasoning_content.as_deref().unwrap_or_default();
        if text.len() > MAX_TEXT || reasoning.len() > MAX_TEXT {
            return Err(Error::Limit);
        }
        if message.refusal.is_some() {
            return Err(Error::Provider);
        }
        match (round, choice.finish_reason.as_str(), &message.tool_calls) {
            (1 | 2, "stop", None) if !text.trim().is_empty() => Ok(Event::Text(text)),
            // DeepSeek 可在调用前附带说明。只交接调用，说明不作为回答或续轮输入。
            (1, "tool_calls", Some([call])) => {
                validate_id(&call.id)?;
                request::validate_name(&call.function.name)?;
                let args = &call.function.arguments;
                if args.len() > MAX_ARGUMENTS {
                    return Err(Error::Limit);
                }
                if call.r#type != "function" || args.trim().is_empty() {
                    return Err(Error::Protocol);
                }
                Ok(Event::Done {
                    id: &call.id,
                    name: &call.function.name,
                    args,
                })
            }
            (_, "length" | "content_filter" | "insufficient_system_resource" | "aborted", _) => {
                Err(Error::Provider)
            }
            _ => Err(Error::Protocol),
        }
    }
}

fn parse(bytes: &[u8]) -> Result<Completion, Error> {
    if bytes.len() > MAX_BODY {
        return Err(Error::Limit);
    }
    serde_json::from_slice(bytes).map_err(|e| {
        if e.is_eof() {
            Error::Disconnected
        } else {
            Error::Protocol
        }
    })
}

/// 向绑定的采样提交完整响应，宿主应在读取时限制响应体为 2 MiB。
/// 工具参数按原文交付，由宿主校验语义并通过 Turn::poll 决定调度。
/// 返回本次响应报告的输入、输出和缓存命中用量，未报告的字段保持未知。
///
/// # Errors
/// 超限、断流、冲突或提供方失败时提交失败事件，返回无正文的分类。
pub fn deliver(
    bytes: &[u8],
    turn: &mut Turn,
    response: ResponseId,
    now: Instant,
) -> Result<Usage, Error> {
    let result = parse(bytes).and_then(|completion| {
        let event = completion.output(response.round)?;
        let usage = completion
            .usage
            .as_ref()
            .map_or_else(Usage::default, |reported| Usage {
                input_tokens: reported.prompt_tokens,
                output_tokens: reported.completion_tokens,
                cached_tokens: reported.prompt_cache_hit_tokens,
            });
        if usage
            .input_tokens
            .zip(usage.cached_tokens)
            .is_some_and(|(total, hits)| hits > total)
        {
            return Err(Error::Protocol);
        }
        turn.model(response, event, now);
        Ok(usage)
    });
    let terminal = match result {
        Ok(_) => Event::Success,
        Err(Error::Disconnected) => Event::Disconnected,
        Err(_) => Event::Failed,
    };
    turn.model(response, terminal, now);
    result
}

#[cfg(test)]
mod tests;
