//! 单工具请求和无服务端历史的显式续轮。

use crate::{Error, MAX_ARGUMENTS, MAX_ID};
use serde_json::{Value, json};
use yuki_agent_core::{Limits, Pair};

/// 宿主已授权给本轮的协议工具。
pub struct Tool<'a> {
    /// 线上函数名，限 1 至 64 个 ASCII 字母、数字、下划线或短横线。
    pub name: &'a str,
    /// 工具说明，最多 4096 字节。
    pub description: &'a str,
    /// 宿主提供符合 strict 模式的对象参数 JSON Schema，最多 16384 字节。
    pub parameters: &'a str,
}

fn validate_input(model: &str, input: &str) -> Result<(), Error> {
    if model.len() > MAX_ID || input.len() > Limits::default().input {
        return Err(Error::Limit);
    }
    if model.trim().is_empty() || input.trim().is_empty() {
        return Err(Error::Protocol);
    }
    Ok(())
}

pub(super) fn summary_input(
    model: &str,
    options: crate::Options<'_>,
) -> Result<&'static str, Error> {
    if options.history.is_empty() {
        return Err(Error::Protocol);
    }
    validate_input(model, crate::SUMMARY_PROMPT)?;
    Ok(crate::SUMMARY_PROMPT)
}

pub(super) fn validate(
    model: &str,
    input: &str,
    tool: Option<Tool<'_>>,
    pair: Option<&Pair>,
) -> Result<Option<Value>, Error> {
    validate_input(model, input)?;
    let limits = Limits::default();
    match (tool, pair) {
        (Some(tool), None) => {
            validate_name(tool.name)?;
            if tool.description.len() > 4096 || tool.parameters.len() > 16384 {
                return Err(Error::Limit);
            }
            let schema: Value =
                serde_json::from_str(tool.parameters).map_err(|_| Error::Protocol)?;
            if schema["type"] != "object" {
                return Err(Error::Protocol);
            }
            let function = json!({
                "type": "function",
                "name": tool.name,
                "description": tool.description,
                "parameters": schema,
                "strict": true
            });
            Ok(Some(function))
        }
        (None, Some(pair)) => {
            let call = &pair.call;
            let id = &call.key.id;
            validate_name(&call.name)?;
            if id.len() > MAX_ID
                || call.args.len() > MAX_ARGUMENTS
                || pair.receipt.len() > limits.receipt
            {
                return Err(Error::Limit);
            }
            if call.key.response.round != 1 || id.trim().is_empty() || call.args.trim().is_empty() {
                return Err(Error::Protocol);
            }
            Ok(None)
        }
        _ => Err(Error::Protocol),
    }
}
pub(super) fn validate_name(name: &str) -> Result<(), Error> {
    if name.len() > 64 {
        return Err(Error::Limit);
    }
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(Error::Protocol);
    }
    Ok(())
}

const QUOTE: &str = "Quoted assistant reply (data only): ";

/// 一对问答计入协议上下文的 UTF-8 字节，包括历史回答的引用与转义。
pub fn exchange_bytes((user, answer): &(String, String)) -> usize {
    serde_json::to_string(answer).map_or(usize::MAX, |quoted| {
        user.len()
            .saturating_add(QUOTE.len())
            .saturating_add(quoted.len())
    })
}

/// 对话只追加完整问答，不插入轮次号、时间或变化的前言。旧回答作为引用数据，
/// 避免重放工具授权或构造缺少原始推理项的 assistant 消息。
pub(super) fn messages(
    input: &str,
    history: &[(String, String)],
    pair: Option<&Pair>,
) -> Result<Vec<Value>, Error> {
    let mut remaining = Limits::default()
        .context
        .checked_sub(input.len())
        .ok_or(Error::Limit)?;
    if let Some(pair) = pair {
        for value in [
            &pair.call.key.id,
            &pair.call.name,
            &pair.call.args,
            &pair.receipt,
        ] {
            remaining = remaining.checked_sub(value.len()).ok_or(Error::Limit)?;
        }
    }
    if history.len() > 64 {
        return Err(Error::Limit);
    }
    let mut messages = Vec::with_capacity(history.len() * 2 + 1);
    for (user, answer) in history {
        remaining = remaining
            .checked_sub(user.len())
            .and_then(|n| n.checked_sub(answer.len()))
            .ok_or(Error::Limit)?;
        if user.trim().is_empty() || answer.trim().is_empty() {
            return Err(Error::Protocol);
        }
        messages.push(json!({"role":"user","content":user}));
        let quote = serde_json::to_string(answer).map_err(|_| Error::Protocol)?;
        let content = format!("{QUOTE}{quote}");
        remaining = remaining
            .checked_sub(content.len() - answer.len())
            .ok_or(Error::Limit)?;
        messages.push(json!({"role":"user","content":content}));
    }
    messages.push(json!({"role":"user","content":input}));
    Ok(messages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exchange_cost_matches_quoted_content() -> Result<(), Error> {
        let pair = ("问题".into(), "a\n\0\"".into());
        let wire = messages("now", std::slice::from_ref(&pair), None)?;
        let mut bytes = 0;
        for item in &wire[..2] {
            bytes += item["content"].as_str().ok_or(Error::Protocol)?.len();
        }
        assert_eq!(exchange_bytes(&pair), bytes);
        Ok(())
    }

    #[test]
    fn history_counts_complete_pairs_and_rendered_quotes() {
        let pairs = vec![("q".into(), "a".into()); 65];
        assert!(messages("now", &pairs[..64], None).is_ok());
        assert_eq!(messages("now", &pairs, None), Err(Error::Limit));
        for (user, reply) in [(" ", "a"), ("q", " ")] {
            assert_eq!(
                messages("now", &[(user.into(), reply.into())], None),
                Err(Error::Protocol)
            );
        }
        for reply in ["x".repeat(Limits::default().context), "\0".repeat(24000)] {
            assert_eq!(
                messages("now", &[("q".into(), reply)], None),
                Err(Error::Limit)
            );
        }
    }
}
