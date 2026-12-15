use super::Reasoning;
use crate::{
    Error, Options, Tool,
    request::{messages, validate},
};
use serde_json::json;
use yuki_agent_core::Pair;

/// 编码首轮（仅传工具）或仅回答的第二轮（仅传首轮调用与回执对）。
///
/// 宿主每次都要重新授权模型、输入和待发送数据，检查调用所属 turn、
/// 函数白名单、参数语义与回执。函数名和参数按协议原文保留。
///
/// 两轮均沿用宿主授权的历史问答与模型支持的推理强度。
/// 若首轮工具调用附带推理项，续轮必须使用 [encode_with_reasoning]。
///
/// # Errors
/// 轮次或协议字段不合法返回 [Error::Protocol]。输入和回执按 core 默认预算，
/// 模型和调用 ID 各限 256 字节，参数限 8192 字节。超限返回 [Error::Limit]。
pub fn encode(
    model: &str,
    input: &str,
    tool: Option<Tool<'_>>,
    pair: Option<&Pair>,
    options: Options<'_>,
) -> Result<Vec<u8>, Error> {
    encode_request(
        model,
        input,
        validate(model, input, tool, pair)?,
        pair,
        options,
        None,
    )
}

/// 将 [super::Decoder::take_reasoning] 返回的加密项放回同一轮的调用之前。
/// 授权要求与 [encode] 相同。宿主应保持相同的模型、输入、历史和强度。
///
/// # Errors
/// 除 [encode] 的错误外，调用身份、名称或参数不匹配返回 [Error::Protocol]。
pub fn encode_with_reasoning(
    model: &str,
    input: &str,
    tool: Option<Tool<'_>>,
    pair: Option<&Pair>,
    options: Options<'_>,
    reasoning: &Reasoning,
) -> Result<Vec<u8>, Error> {
    encode_request(
        model,
        input,
        validate(model, input, tool, pair)?,
        pair,
        options,
        Some(reasoning),
    )
}

/// 仅对宿主已授权的历史前缀生成摘要，不提供工具或重放工具回执。
/// 调用方必须单独授权本次请求，校验摘要后再替换历史。
///
/// # Errors
/// 空历史或无效字段返回 [Error::Protocol]，超过请求预算返回 [Error::Limit]。
pub fn encode_summary(model: &str, options: Options<'_>) -> Result<Vec<u8>, Error> {
    let input = crate::request::summary_input(model, options)?;
    encode_request(model, input, None, None, options, None)
}

fn encode_request(
    model: &str,
    input: &str,
    function: Option<serde_json::Value>,
    pair: Option<&Pair>,
    options: Options<'_>,
    reasoning: Option<&Reasoning>,
) -> Result<Vec<u8>, Error> {
    let mut items = messages(input, options.history, pair)?;
    if let Some(item) = reasoning {
        let call = &pair.ok_or(Error::Protocol)?.call;
        if call.key.response != item.response
            || call.key.id != item.call_id
            || call.name != item.name
            || call.args != item.args
        {
            return Err(Error::Protocol);
        }
        items.push(json!({
            "type": "reasoning", "id": item.id, "summary": [],
            "encrypted_content": item.encrypted
        }));
    }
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
    let mut body = json!({
        "model": model,
        "input": items,
        "store": false,
        "reasoning": {"effort": options.effort.as_str()},
        "stream": true,
        "parallel_tool_calls": false,
        "tools": tools,
        "tool_choice": choice
    });
    if let Some(key) = options.prompt_cache_key {
        crate::request::validate_name(key)?;
        body["prompt_cache_key"] = json!(key);
    }
    if choice == "auto" {
        body["include"] = json!(["reasoning.encrypted_content"]);
    }
    serde_json::to_vec(&body).map_err(|_| Error::Protocol)
}

#[cfg(test)]
mod tests;
