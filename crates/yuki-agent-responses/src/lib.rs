//! 单请求 Responses 协议适配。宿主绑定采样、驱动超时并决定工具授权。
//! 每轮新建一个 Decoder，网络读取结束时调用 eof，等待期间仍须轮询 Turn。

mod events;
mod json;
mod request;

pub use request::{Tool, encode};

use std::time::Instant;
use yuki_agent_core::{Event, ResponseId, Turn};

const MAX_ARGUMENTS: usize = 8192;
const MAX_TEXT: usize = 65536;
const MAX_ID: usize = 256;
const MAX_FRAME: usize = 256 * 1024;
const MAX_TOTAL: usize = 2 * 1024 * 1024;
const MAX_EVENTS: usize = 16384;

/// 无载荷的失败分类，避免将远端回显或用户输入带入诊断。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// 无效帧、冲突或不支持的输出。
    Protocol,
    /// 本地协议预算不足。
    Limit,
    /// 提供方报告失败或未完成。
    Provider,
    /// 未收到成功终态。
    Disconnected,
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
            events: events::Events::default(),
            frame: Vec::new(),
            line_start: 0,
            cr: false,
            bytes: 0,
            count: 0,
            terminal: false,
        }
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
                Output::Call { id, name, args } => Event::Done { id, name, args },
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
        let output = self.events.accept(json)?;
        if matches!(output, Some(Output::Call { .. })) && self.response.round != 1 {
            return Err(Error::Protocol);
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests;
