//! 一个本地请求只绑定一个远端响应。增量留在这里，直到完整响应核对成功。

use super::Output;
use crate::{Error, MAX_ARGUMENTS, MAX_ID, MAX_TEXT};
use serde_json::Value;

#[cfg(test)]
mod tests;

pub(super) struct Events {
    pub(super) usage: crate::Usage,
    pub(super) continuation: Option<(String, String)>,
    round: usize,
    reasoning: Option<Reasoning>,
    response: Option<String>,
    sequence: Option<u64>,
    item: Option<Item>,
}

// 跨事件复核推理项，明文与摘要都不进入 Turn。
struct Reasoning {
    id: String,
    encrypted: Option<String>,
    done: bool,
}

#[derive(PartialEq)]
enum Kind {
    Message,
    Call { id: String, name: String },
}

struct Item {
    id: String,
    kind: Kind,
    // 区分没有增量与已收到空增量，后者也必须逐字匹配终值。
    data: Option<String>,
    sealed: bool,
    part_added: bool,
    done: bool,
}

fn require(condition: bool) -> Result<(), Error> {
    condition.then_some(()).ok_or(Error::Protocol)
}

fn usage(value: &Value) -> Result<crate::Usage, Error> {
    fn count(value: &Value) -> Result<Option<u64>, Error> {
        if value.is_null() {
            return Ok(None);
        }
        value.as_u64().map(Some).ok_or(Error::Protocol)
    }
    let details = &value["input_tokens_details"];
    require(value.is_null() || value.is_object())?;
    require(details.is_null() || details.is_object())?;
    let counts = crate::Usage {
        input_tokens: count(&value["input_tokens"])?,
        output_tokens: count(&value["output_tokens"])?,
        cached_tokens: count(&details["cached_tokens"])?,
    };
    require(
        !counts
            .input_tokens
            .zip(counts.cached_tokens)
            .is_some_and(|(i, c)| c > i),
    )?;
    Ok(counts)
}

fn string(value: &Value) -> Result<&str, Error> {
    value.as_str().ok_or(Error::Protocol)
}

fn identifier(value: &Value) -> Result<String, Error> {
    let id = string(value)?;
    if id.len() > MAX_ID {
        return Err(Error::Limit);
    }
    require(!id.is_empty() && !id.chars().any(|c| c.is_control() || c.is_whitespace()))?;
    Ok(id.to_owned())
}

fn single(value: &Value) -> Result<&Value, Error> {
    match value.as_array().map(Vec::as_slice) {
        Some([one]) => Ok(one),
        _ => Err(Error::Protocol),
    }
}

fn text(part: &Value) -> Result<&str, Error> {
    require(part["type"] == "output_text")?;
    string(&part["text"])
}

impl Item {
    fn read(value: &Value, full: bool) -> Result<Self, Error> {
        let phase = if full { "completed" } else { "in_progress" };
        require(value.get("status").is_none_or(|s| s == phase))?;
        let (kind, data) = match string(&value["type"])? {
            "function_call" => (
                Kind::Call {
                    id: identifier(&value["call_id"])?,
                    name: {
                        let name = string(&value["name"])?;
                        crate::request::validate_name(name)?;
                        name.to_owned()
                    },
                },
                string(&value["arguments"])?,
            ),
            "message" => {
                require(value["role"] == "assistant")?;
                let content = &value["content"];
                let body = if full {
                    text(single(content)?)?
                } else {
                    require(content.as_array().is_some_and(Vec::is_empty))?;
                    ""
                };
                (Kind::Message, body)
            }
            _ => return Err(Error::Protocol),
        };
        let mut item = Self {
            id: identifier(&value["id"])?,
            kind,
            data: None,
            sealed: full,
            part_added: false,
            done: full,
        };
        if full {
            item.finish(data)?;
        } else {
            require(data.is_empty())?;
        }
        Ok(item)
    }

    fn limit(&self) -> usize {
        match self.kind {
            Kind::Call { .. } => MAX_ARGUMENTS,
            Kind::Message => MAX_TEXT,
        }
    }

    fn finish(&mut self, data: &str) -> Result<(), Error> {
        if data.len() > self.limit() {
            return Err(Error::Limit);
        }
        if let Some(previous) = &self.data {
            require(previous == data)?;
        } else {
            self.data = Some(data.to_owned());
        }
        self.sealed = true;
        Ok(())
    }

    fn fragment(&mut self, event: &Value, tag: &str) -> Result<(), Error> {
        require(!self.done && event["item_id"] == self.id)?;
        match &self.kind {
            Kind::Message => {
                require(event["content_index"].as_u64() == Some(0))?;
                match tag {
                    "response.content_part.added" => {
                        require(
                            !self.part_added
                                && self.data.is_none()
                                && text(&event["part"])?.is_empty(),
                        )?;
                        self.part_added = true;
                        return Ok(());
                    }
                    "response.content_part.done" => return self.finish(text(&event["part"])?),
                    "response.output_text.done" => return self.finish(string(&event["text"])?),
                    "response.output_text.delta" => {}
                    _ => return Err(Error::Protocol),
                }
            }
            Kind::Call { id, name } => {
                require(
                    event.get("name").is_none_or(|v| v == name)
                        && event.get("call_id").is_none_or(|v| v == id),
                )?;
                match tag {
                    "response.function_call_arguments.done" => {
                        return self.finish(string(&event["arguments"])?);
                    }
                    "response.function_call_arguments.delta" => {}
                    _ => return Err(Error::Protocol),
                }
            }
        }
        require(!self.sealed)?;
        let delta = string(&event["delta"])?;
        let limit = self.limit();
        let data = self.data.get_or_insert_default();
        if delta.len() > limit - data.len() {
            return Err(Error::Limit);
        }
        data.push_str(delta);
        Ok(())
    }
}

impl Events {
    pub(super) fn new(round: usize) -> Self {
        Self {
            usage: crate::Usage::default(),
            continuation: None,
            round,
            reasoning: None,
            response: None,
            sequence: None,
            item: None,
        }
    }

    fn reasoning(&mut self, value: &Value, done: bool) -> Result<(), Error> {
        let phase = if done { "completed" } else { "in_progress" };
        require(
            matches!(self.round, 1 | 2)
                && value["type"] == "reasoning"
                && value.get("status").is_none_or(|s| s == phase),
        )?;
        let id = identifier(&value["id"])?;
        let encrypted = match &value["encrypted_content"] {
            Value::Null => None,
            Value::String(data) if !data.trim().is_empty() => Some(data.clone()),
            _ => return Err(Error::Protocol),
        };
        if let Some(known) = &self.reasoning {
            require(done && known.id == id)?;
            require(known.encrypted.is_none() || known.encrypted == encrypted)?;
        } else {
            require(self.item.is_none())?;
        }
        self.reasoning = Some(Reasoning {
            id,
            done,
            encrypted,
        });
        Ok(())
    }

    fn read_item(&self, value: &Value, full: bool) -> Result<Item, Error> {
        let item = Item::read(value, full)?;
        require(self.round == 1 || (self.round == 2 && item.kind == Kind::Message))?;
        require(
            self.reasoning
                .as_ref()
                .is_none_or(|r| r.done && r.id != item.id),
        )?;
        Ok(item)
    }

    fn complete_item(&mut self, value: &Value) -> Result<(), Error> {
        let full = self.read_item(value, true)?;
        if let Some(known) = &self.item {
            require(
                known.id == full.id
                    && known.kind == full.kind
                    && (known.data.is_none() || known.data == full.data),
            )?;
        }
        self.item = Some(full);
        Ok(())
    }

    pub(super) fn accept(&mut self, event: Value) -> Result<Option<Output>, Error> {
        let tag = string(&event["type"])?;
        if matches!(tag, "error" | "response.failed" | "response.incomplete") {
            return Err(Error::Provider);
        }
        if let Some(sequence) = event.get("sequence_number") {
            let next = sequence.as_u64().ok_or(Error::Protocol)?;
            require(self.sequence.is_none_or(|last| next > last))?;
            self.sequence = Some(next);
        }
        let response = &event["response"];
        if tag == "response.created" {
            require(self.response.is_none())?;
            self.response = Some(identifier(&response["id"])?);
        }
        let remote = self.response.as_ref().ok_or(Error::Protocol)?;
        require(event.get("response_id").is_none_or(|v| v == remote))?;
        match tag {
            "response.created" | "response.in_progress" => {
                require(
                    self.item.is_none()
                        && self.reasoning.is_none()
                        && response["id"] == *remote
                        && response["error"].is_null()
                        && response["incomplete_details"].is_null()
                        && response.get("status").is_none_or(|s| s == "in_progress")
                        && response
                            .get("output")
                            .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty)),
                )?;
            }
            "response.completed" => {
                require(
                    response["id"] == *remote
                        && response["status"] == "completed"
                        && response["error"].is_null()
                        && response["incomplete_details"].is_null(),
                )?;
                let output = match response["output"].as_array().map(Vec::as_slice) {
                    Some([item]) if self.reasoning.is_none() => item,
                    Some([reasoning, item]) => {
                        self.reasoning(reasoning, true)?;
                        item
                    }
                    _ => return Err(Error::Protocol),
                };
                self.complete_item(output)?;
                let item = self.item.take().ok_or(Error::Protocol)?;
                let data = item.data.ok_or(Error::Protocol)?;
                let counts = usage(&response["usage"])?;
                if matches!(item.kind, Kind::Call { .. })
                    && let Some(reasoning) = self.reasoning.take()
                {
                    self.continuation =
                        Some((reasoning.id, reasoning.encrypted.ok_or(Error::Protocol)?));
                }
                self.usage = counts;
                return Ok(Some(match item.kind {
                    Kind::Message => Output::Text(data),
                    Kind::Call { id, name } => Output::Call {
                        id,
                        name,
                        args: data,
                    },
                }));
            }
            _ => {
                let index = event["output_index"].as_u64().ok_or(Error::Protocol)?;
                if matches!(
                    tag,
                    "response.output_item.added" | "response.output_item.done"
                ) && event["item"]["type"] == "reasoning"
                {
                    require(index == 0 && self.item.is_none())?;
                    self.reasoning(&event["item"], tag == "response.output_item.done")?;
                    return Ok(None);
                }
                require(index == u64::from(self.reasoning.is_some()))?;
                match tag {
                    "response.output_item.added" => {
                        require(self.item.is_none())?;
                        self.item = Some(self.read_item(&event["item"], false)?);
                    }
                    "response.output_item.done" => self.complete_item(&event["item"])?,
                    _ => self
                        .item
                        .as_mut()
                        .ok_or(Error::Protocol)?
                        .fragment(&event, tag)?,
                }
            }
        }
        Ok(None)
    }
}
