use crate::{Error, Tool, request::validate};
use serde_json::json;
use yuki_agent_core::Pair;

/// 编码首轮（仅传工具）或仅回答的第二轮（仅传首轮调用与回执对）。
///
/// 宿主每次都要重新授权模型、输入和待发送数据，检查调用所属 turn、
/// 函数白名单、参数语义与回执。函数名和参数按协议原文保留。
///
/// 只有带完整回执的续轮可通过 thinking 启用推理，首轮始终禁用。
///
/// # Errors
/// 轮次或协议字段不合法返回 [Error::Protocol]。输入和回执按 core 默认预算，
/// 模型和调用 ID 各限 256 字节，参数限 8192 字节。超限返回 [Error::Limit]。
pub fn encode(
    model: &str,
    input: &str,
    tool: Option<Tool<'_>>,
    pair: Option<&Pair>,
    thinking: bool,
) -> Result<Vec<u8>, Error> {
    let function = validate(model, input, tool, pair)?;
    let mut items = vec![json!({"role":"user","content":input})];
    if let Some(pair) = pair {
        let call = &pair.call;
        let id = &call.key.id;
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
    }
    let choice = if function.is_some() { "auto" } else { "none" };
    let tools: Vec<_> = function.into_iter().collect();
    serde_json::to_vec(&json!({
        "model": model,
        "input": items,
        "store": false,
        "reasoning": {"effort": if thinking && pair.is_some() { "medium" } else { "none" }},
        "stream": true,
        "parallel_tool_calls": false,
        "tools": tools,
        "tool_choice": choice
    }))
    .map_err(|_| Error::Protocol)
}

#[cfg(test)]
mod tests;
