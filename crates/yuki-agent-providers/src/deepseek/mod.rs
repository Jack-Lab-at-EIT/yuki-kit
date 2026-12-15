//! DeepSeek [Chat Completions](https://api-docs.deepseek.com/guides/tool_calls/)。
//! 使用非流式模式，只保留一次串行工具调用与显式回执。

use crate::{Error, MAX_ARGUMENTS, MAX_ID, MAX_TEXT, Tool, request};
use serde::{Deserialize, de::IgnoredAny};
use serde_json::json;
use std::time::Instant;
use yuki_agent_core::{Event, Pair, ResponseId, Turn};

const MAX_BODY: usize = 2 * 1024 * 1024;

/// 首轮只传工具，续轮只传获准的完整调用与回执。宿主负责复核模型、工具和参数授权。
/// 仅当携带回执且 `thinking` 为真时启用[回答思考](https://api-docs.deepseek.com/guides/thinking_mode/)。
/// 回答轮不提供工具，也不回传思考内容。
///
/// # Errors
/// 轮次或字段无效返回 [Error::Protocol]，超过请求预算返回 [Error::Limit]。
pub fn encode(
    model: &str,
    input: &str,
    tool: Option<Tool<'_>>,
    pair: Option<&Pair>,
    thinking: bool,
) -> Result<Vec<u8>, Error> {
    let function = request::validate(model, input, tool, pair)?;
    let mut messages = vec![json!({"role": "user", "content": input})];
    if let Some(pair) = pair {
        let call = &pair.call;
        messages.push(json!({
            "role": "assistant", "content": null,
            "tool_calls": [{"id": call.key.id, "type": "function",
                            "function": {"name": call.name, "arguments": call.args}}]
        }));
        messages.push(json!({"role":"tool", "tool_call_id":call.key.id, "content":pair.receipt}));
    }
    let mode = if pair.is_some() && thinking {
        "enabled"
    } else {
        "disabled"
    };
    let mut body = json!({
        "model": model,
        "stream": false,
        "thinking": {"type": mode},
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
        if !reasoning.is_empty()
            && (round != 2 || choice.finish_reason != "stop" || message.tool_calls.is_some())
        {
            return Err(Error::Protocol);
        }
        if message.refusal.is_some() {
            return Err(Error::Provider);
        }
        match (round, choice.finish_reason.as_str(), &message.tool_calls) {
            (1 | 2, "stop", None) if !text.trim().is_empty() => Ok(Event::Text(text)),
            (1, "tool_calls", Some([call])) if text.is_empty() => {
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
///
/// # Errors
/// 超限、断流、冲突或提供方失败时提交失败事件，返回无正文的分类。
pub fn deliver(
    bytes: &[u8],
    turn: &mut Turn,
    response: ResponseId,
    now: Instant,
) -> Result<(), Error> {
    let result = parse(bytes).and_then(|completion| {
        let event = completion.output(response.round)?;
        turn.model(response, event, now);
        Ok(())
    });
    let terminal = match result {
        Ok(()) => Event::Success,
        Err(Error::Disconnected) => Event::Disconnected,
        Err(_) => Event::Failed,
    };
    turn.model(response, terminal, now);
    result
}

#[cfg(test)]
mod tests;
