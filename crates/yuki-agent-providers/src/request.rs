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

pub(super) fn validate(
    model: &str,
    input: &str,
    tool: Option<Tool<'_>>,
    pair: Option<&Pair>,
) -> Result<Option<Value>, Error> {
    let limits = Limits::default();
    if model.len() > MAX_ID || input.len() > limits.input {
        return Err(Error::Limit);
    }
    if model.trim().is_empty() || input.trim().is_empty() {
        return Err(Error::Protocol);
    }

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
