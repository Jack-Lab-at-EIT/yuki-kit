//! 单请求 Responses 协议适配。宿主绑定采样、驱动超时并决定工具授权。
//! 每轮新建一个 Decoder，网络读取结束时调用 eof，等待期间仍须轮询 Turn。

mod events;
mod json;
mod request;
use crate::Error;

pub use request::{encode, encode_summary, encode_with_reasoning};

use std::time::Instant;
use yuki_agent_core::{Event, ResponseId, Turn};

const MAX_FRAME: usize = 256 * 1024;
const MAX_TOTAL: usize = 2 * 1024 * 1024;
const MAX_EVENTS: usize = 16384;

/// 同一工具调用续轮专用的加密推理项。宿主只在当前 turn 内暂存，不写入会话历史或日志。
pub struct Reasoning {
    response: ResponseId,
    call_id: String,
    name: String,
    args: String,
    id: String,
    encrypted: String,
}

enum Output {
    Text(String),
    Call {
        id: String,
        name: String,
        args: String,
    },
}

/// 只在通过完整响应复核后向绑定的采样交付输出。终态后忽略晚帧。
pub struct Decoder {
    response: ResponseId,
    events: events::Events,
    continuation: Option<Reasoning>,
    frame: Vec<u8>,
    line_start: usize,
    cr: bool,
    bytes: usize,
    count: usize,
    terminal: bool,
}

impl Decoder {
    /// 使用 Turn::poll 交付的本地采样标识。
    pub fn new(response: ResponseId) -> Self {
        Self {
            response,
            events: events::Events::new(response.round),
            continuation: None,
            frame: Vec::new(),
            line_start: 0,
            cr: false,
            bytes: 0,
            count: 0,
            terminal: false,
        }
    }

    /// 已复核的完成响应所报告的用量。未报告的字段保留为空。
    pub fn usage(&self) -> crate::Usage {
        self.events.usage
    }

    /// 仅在成功完成的工具响应中可取出一次。若存在，续轮必须使用 [encode_with_reasoning]。
    pub fn take_reasoning(&mut self) -> Option<Reasoning> {
        self.continuation.take()
    }

    /// 接受任意分块。返回 true 表示应停止读取，实际调度仍以 Turn::poll 为准。
    pub fn push(&mut self, turn: &mut Turn, bytes: &[u8], now: Instant) -> Result<bool, Error> {
        if self.terminal {
            return Ok(true);
        }
        for &byte in bytes {
            let output = match self.byte(byte) {
                Ok(Some(output)) => output,
                Ok(None) => continue,
                Err(error) => {
                    self.terminal = true;
                    turn.model(self.response, Event::Failed, now);
                    return Err(error);
                }
            };
            self.terminal = true;
            let event = match &output {
                Output::Text(text) => Event::Text(text),
                Output::Call { id, name, args } => {
                    if let Some((item_id, encrypted)) = self.events.continuation.take() {
                        self.continuation = Some(Reasoning {
                            response: self.response,
                            call_id: id.clone(),
                            name: name.clone(),
                            args: args.clone(),
                            id: item_id,
                            encrypted,
                        });
                    }
                    Event::Done { id, name, args }
                }
            };
            turn.model(self.response, event, now);
            turn.model(self.response, Event::Success, now);
            return Ok(true);
        }
        Ok(false)
    }

    /// 断流不会把缓冲中的完整工具项升级成成功响应。
    pub fn eof(&mut self, turn: &mut Turn, now: Instant) -> Result<(), Error> {
        if self.terminal {
            return Ok(());
        }
        self.terminal = true;
        turn.model(self.response, Event::Disconnected, now);
        Err(Error::Disconnected)
    }

    fn byte(&mut self, byte: u8) -> Result<Option<Output>, Error> {
        self.bytes += 1;
        if self.bytes > MAX_TOTAL {
            return Err(Error::Limit);
        }
        // 按字节归一化换行，保留跨读取边界的 CRLF。
        let was_cr = std::mem::replace(&mut self.cr, byte == b'\r');
        if was_cr && byte == b'\n' {
            return Ok(None);
        }
        if self.frame.len() >= MAX_FRAME {
            return Err(Error::Limit);
        }
        if !matches!(byte, b'\r' | b'\n') {
            self.frame.push(byte);
        } else if self.line_start == self.frame.len() {
            let result = self.dispatch();
            self.frame.clear();
            self.line_start = 0;
            return result;
        } else {
            self.frame.push(b'\n');
            self.line_start = self.frame.len();
        }
        Ok(None)
    }

    fn dispatch(&mut self) -> Result<Option<Output>, Error> {
        let frame = std::str::from_utf8(&self.frame).map_err(|_| Error::Protocol)?;
        let mut data = String::new();
        let mut kind = None;
        for line in frame.lines() {
            let (key, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match key {
                "data" => {
                    data.push_str(value);
                    data.push('\n');
                }
                "event" if kind.is_none() => kind = Some(value),
                "" | "id" | "retry" => {}
                _ => return Err(Error::Protocol),
            }
        }
        if data.is_empty() && kind.is_none() {
            return Ok(None);
        }
        self.count += 1;
        if self.count > MAX_EVENTS {
            return Err(Error::Limit);
        }
        let json::Unique(json) = serde_json::from_str(&data).map_err(|_| Error::Protocol)?;
        if kind.is_some() && kind != json.get("type").and_then(|v| v.as_str()) {
            return Err(Error::Protocol);
        }
        self.events.accept(json)
    }
}

#[cfg(test)]
mod tests;
