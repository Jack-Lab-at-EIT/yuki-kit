//! 单所有者逐帧驱动的离线对话。宿主串行提交事件，在等待期间也须定时 poll。
//! 领取工具请求是调度交接点，宿主自行校验权限、跟踪任务并在实际完成后回收。

mod conversation;
pub use conversation::{BudgetReport, Conversation};

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// 每轮对话的上限。字节按 UTF-8 载荷计算。
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// 最大采样次数。
    pub rounds: usize,
    /// 所有响应中的不同调用总数。
    pub tools: usize,
    /// 包含等待宿主的总时长。
    pub duration: Duration,
    /// 用户输入。
    pub input: usize,
    /// 单个调用参数。
    pub arguments: usize,
    /// 单个回执。
    pub receipt: usize,
    /// 输入、当前文本、调用标识、名称、参数与回执的合计。
    pub context: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            rounds: 8,
            tools: 16,
            duration: Duration::from_secs(120),
            input: 16384,
            arguments: 8192,
            receipt: 32768,
            context: 131072,
        }
    }
}

/// 适配器将一次上游响应绑定到一次采样，不得跨请求复用。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResponseId {
    /// 宿主提供的唯一 turn 标识。
    pub turn: u64,
    /// 从 1 开始的采样序号。
    pub round: usize,
}

/// 调用与回执的完整关联键。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Key {
    /// 所属采样。
    pub response: ResponseId,
    /// 响应内的调用标识。
    pub id: String,
}

/// 待宿主解析和授权的数据。
#[derive(Debug)]
pub struct Call {
    /// 回执须原样带回此键。
    pub key: Key,
    /// 宿主注册的工具名，模型可能给出未知名称。
    pub name: String,
    /// 完整原始参数。
    pub args: String,
}

/// 上下文裁剪的最小单位。
#[derive(Debug)]
pub struct Pair {
    /// 已完成的请求。
    pub call: Call,
    /// 宿主允许返回给模型的结果。
    pub receipt: String,
}

/// 由模型适配器提供的帧。
#[derive(Debug)]
pub enum Event<'a> {
    /// 当前响应文本增量。
    Text(&'a str),
    /// 参数分块，可按 id 交错。
    Part {
        id: &'a str,
        name: &'a str,
        chunk: &'a str,
    },
    /// 完整项，若有分块必须与拼接结果完全一致。
    Done {
        id: &'a str,
        name: &'a str,
        args: &'a str,
    },
    /// 整次响应明确成功。
    Success,
    /// 上游失败。
    Failed,
    /// 未取得明确终态。
    Disconnected,
}

/// 唯一终态或创建时的拒绝原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// 无后续调用。
    Success,
    /// 已接受停止。
    Stopped,
    /// 不完整或冲突的调用。
    Protocol,
    /// 响应失败或断流。
    ModelFailed,
    /// 宿主拒绝或执行失败。
    Rejected,
    /// 总时长耗尽。
    Timeout,
    /// 采样次数耗尽。
    Rounds,
    /// 工具次数耗尽。
    Tools,
    /// 输入过长。
    Input,
    /// 参数过长。
    Arguments,
    /// 回执过长。
    Receipt,
    /// 当前响应及输入无法放入上下文。
    Context,
}

/// 一次性交付。借用结束后方可继续推进。
#[derive(Debug)]
pub enum Action<'a> {
    /// 请求一次模型响应。
    Sample {
        response: ResponseId,
        input: &'a str,
        history: &'a VecDeque<Pair>,
    },
    /// 请求宿主校验并串行处理。拒绝时调用 Turn::reject。
    Tool(&'a Call),
    /// 结束观察，宿主仍负责在途工作的取消和实际回收。
    Finished(End),
}

struct Pending {
    call: Call,
    complete: bool,
}
#[derive(PartialEq)]
enum Phase {
    Ready,
    Sampling,
    Dispatch,
    Waiting,
    Finished(End),
    Closed,
}

/// 每个 turn 独占状态。所有 now 使用同一单调时钟，按时间顺序传入。
pub struct Turn {
    limits: Limits,
    start: Instant,
    response: ResponseId,
    phase: Phase,
    input: String,
    text: String,
    history: VecDeque<Pair>,
    pending: VecDeque<Pending>,
    receipt: String,
    used: usize,
    tools: usize,
}
impl Turn {
    /// 创建对话，超限输入在复制前拒绝。
    pub fn new(turn: u64, input: &str, limits: Limits, now: Instant) -> Result<Self, End> {
        if input.len() > limits.input {
            return Err(End::Input);
        }
        if input.len() > limits.context {
            return Err(End::Context);
        }
        Ok(Self {
            limits,
            start: now,
            response: ResponseId { turn, round: 0 },
            phase: Phase::Ready,
            input: input.into(),
            text: String::new(),
            history: VecDeque::new(),
            pending: VecDeque::new(),
            receipt: String::new(),
            used: input.len(),
            tools: 0,
        })
    }
    /// 当前响应草稿，在下一次采样开始时重置，停止后可继续读取。
    pub fn text(&self) -> &str {
        &self.text
    }
    /// 停止优先于尚未交接的请求，既有终态不可改写。
    pub fn stop(&mut self) {
        self.finish(End::Stopped)
    }
    fn finish(&mut self, end: End) {
        if !matches!(self.phase, Phase::Finished(_) | Phase::Closed) {
            self.pending.clear();
            self.receipt.clear();
            self.phase = Phase::Finished(end);
        }
    }
    fn tick(&mut self, now: Instant) {
        if now.duration_since(self.start) >= self.limits.duration {
            self.finish(End::Timeout)
        }
    }
    /// 领取下一项工作或终态。等待输入或已交付终态时为 None。
    pub fn poll(&mut self, now: Instant) -> Option<Action<'_>> {
        self.tick(now);
        if self.phase == Phase::Ready && self.response.round >= self.limits.rounds {
            self.finish(End::Rounds)
        }
        match self.phase {
            Phase::Ready => {
                self.response.round += 1;
                self.phase = Phase::Sampling;
                self.used -= self.text.len();
                self.text = String::new();
                Some(Action::Sample {
                    response: self.response,
                    input: &self.input,
                    history: &self.history,
                })
            }
            Phase::Dispatch => {
                self.phase = Phase::Waiting;
                Some(Action::Tool(&self.pending.front()?.call))
            }
            Phase::Finished(end) => {
                self.phase = Phase::Closed;
                Some(Action::Finished(end))
            }
            _ => None,
        }
    }
    /// 仅接受正在采样的响应，忽略迟到或其他 turn 的帧。
    pub fn model(&mut self, response: ResponseId, event: Event<'_>, now: Instant) {
        self.tick(now);
        if self.phase != Phase::Sampling || response != self.response {
            return;
        }
        if let Err(end) = self.frame(event) {
            self.finish(end)
        }
    }
    fn frame(&mut self, event: Event<'_>) -> Result<(), End> {
        match event {
            Event::Failed | Event::Disconnected => return Err(End::ModelFailed),
            Event::Text(s) => {
                self.reserve(s.len())?;
                self.text.push_str(s)
            }
            Event::Part { id, name, chunk } => self.item(id, name, chunk, false)?,
            Event::Done { id, name, args } => self.item(id, name, args, true)?,
            Event::Success => {
                if self.pending.is_empty() {
                    return Err(End::Success);
                }
                if self.pending.iter().any(|p| !p.complete) {
                    return Err(End::Protocol);
                }
                self.phase = Phase::Dispatch;
            }
        }
        Ok(())
    }
    fn item(&mut self, id: &str, name: &str, data: &str, done: bool) -> Result<(), End> {
        if id.is_empty() || name.is_empty() {
            return Err(End::Protocol);
        }
        if let Some(i) = self.pending.iter().position(|p| p.call.key.id == id) {
            let p = &self.pending[i];
            if p.call.name != name {
                return Err(End::Protocol);
            }
            if done {
                if p.call.args != data {
                    return Err(End::Protocol);
                }
                self.pending[i].complete = true;
            } else {
                if p.complete {
                    return Err(End::Protocol);
                }
                if data.len() > self.limits.arguments - p.call.args.len() {
                    return Err(End::Arguments);
                }
                self.reserve(data.len())?;
                self.pending[i].call.args.push_str(data);
            }
        } else {
            if self.tools >= self.limits.tools {
                return Err(End::Tools);
            }
            if data.len() > self.limits.arguments {
                return Err(End::Arguments);
            }
            self.reserve(id.len() + name.len() + data.len())?;
            self.tools += 1;
            self.pending.push_back(Pending {
                call: Call {
                    key: Key {
                        response: self.response,
                        id: id.into(),
                    },
                    name: name.into(),
                    args: data.into(),
                },
                complete: done,
            });
        }
        Ok(())
    }
    // 当前采样的调用必须全部交回，只有更早采样的完整对可以淘汰。
    fn reserve(&mut self, n: usize) -> Result<(), End> {
        while n > self.limits.context - self.used {
            if self
                .history
                .front()
                .is_none_or(|p| p.call.key.response == self.response)
            {
                return Err(End::Context);
            }
            let Pair { call, receipt } = self.history.pop_front().ok_or(End::Context)?;
            self.used -= call.key.id.len() + call.name.len() + call.args.len() + receipt.len();
        }
        self.used += n;
        Ok(())
    }
    fn active(&self, key: &Key) -> bool {
        self.phase == Phase::Waiting && self.pending.front().is_some_and(|p| p.call.key == *key)
    }
    /// 仅提交已获准进入上下文的回执分块。complete 表示宿主工作已结束。
    pub fn receipt(&mut self, key: &Key, chunk: &str, complete: bool, now: Instant) {
        self.tick(now);
        if !self.active(key) {
            return;
        }
        if chunk.len() > self.limits.receipt - self.receipt.len() {
            self.finish(End::Receipt);
            return;
        }
        if let Err(end) = self.reserve(chunk.len()) {
            self.finish(end);
            return;
        }
        self.receipt.push_str(chunk);
        if complete && let Some(p) = self.pending.pop_front() {
            self.history.push_back(Pair {
                call: p.call,
                receipt: std::mem::take(&mut self.receipt),
            });
            self.phase = if self.pending.is_empty() {
                Phase::Ready
            } else {
                Phase::Dispatch
            };
        }
    }
    /// 拒绝当前调用并丢弃未派发请求。
    pub fn reject(&mut self, key: &Key, now: Instant) {
        self.tick(now);
        if self.active(key) {
            self.finish(End::Rejected)
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod limits;
