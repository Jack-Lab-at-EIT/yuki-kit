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

/// 编码首轮（仅传工具）或仅回答的第二轮（仅传首轮调用与回执对）。
///
/// 宿主每次都要重新授权模型、输入和待发送数据，检查调用所属 turn、
/// 函数白名单、参数语义与回执。函数名和参数按协议原文保留。
///
/// # Errors
/// 轮次或协议字段不合法返回 [Error::Protocol]。输入和回执按 core 默认预算，
/// 模型和调用 ID 各限 256 字节，参数限 8192 字节。超限返回 [Error::Limit]。
pub fn encode(
    model: &str,
    input: &str,
    tool: Option<Tool<'_>>,
    pair: Option<&Pair>,
) -> Result<Vec<u8>, Error> {
    let limits = Limits::default();
    if model.len() > MAX_ID || input.len() > limits.input {
        return Err(Error::Limit);
    }
    if model.trim().is_empty() || input.trim().is_empty() {
        return Err(Error::Protocol);
    }

    let mut items = vec![json!({"role": "user", "content": input})];
    let (tools, choice) = match (tool, pair) {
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
            (vec![function], "auto")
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
            items.push(json!({
                "type": "function_call",
                "call_id": id,
                "name": call.name,
                "arguments": call.args
            }));
            items.push(json!({
                "type": "function_call_output",
                "call_id": id,
                "output": pair.receipt
            }));
            (vec![], "none")
        }
        _ => return Err(Error::Protocol),
    };

    serde_json::to_vec(&json!({
        "model": model,
        "input": items,
        "store": false,
        "stream": true,
        "parallel_tool_calls": false,
        "tools": tools,
        "tool_choice": choice
    }))
    .map_err(|_| Error::Protocol)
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

#[cfg(test)]
mod tests;
