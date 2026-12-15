//! 按厂商组织的有界协议编解码。传输、授权和工具执行归调用方。
pub mod deepseek;
mod models;
pub mod openai;
mod request;
pub use models::{Model, Provider, SUMMARY_PROMPT, model};
pub use request::{Tool, exchange_bytes};

const MAX_ARGUMENTS: usize = 8192;
const MAX_TEXT: usize = 65536;
const MAX_ID: usize = 256;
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

/// 推理强度。宿主按所选模型的可用档位设置。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Effort {
    /// 低。
    Low,
    /// 中。
    #[default]
    Medium,
    /// 高。
    High,
    /// 超高。
    XHigh,
    /// 最大。
    Max,
}

impl Effort {
    /// 提供方请求使用的标准字段值。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
        }
    }
}

/// 本次请求的强度与宿主允许复用的完整历史，按时间升序。
#[derive(Clone, Copy, Default)]
pub struct Options<'a> {
    /// 模型支持的推理强度。
    pub effort: Effort,
    /// OpenAI 可选的匿名会话键，限 1–64 个 ASCII 字母、数字、下划线或短横线。
    /// 宿主在会话内保持相同的值，不得使用路径、密钥或用户文本。DeepSeek 忽略此项。
    pub prompt_cache_key: Option<&'a str>,
    /// 历史只包含用户输入和已经交付的回答。
    pub history: &'a [(String, String)],
}

/// 一次采样的服务端计数。缺报和零命中分别表示。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// 提供方报告的输入 token。
    pub input_tokens: Option<u64>,
    /// 提供方报告的输出 token。
    pub output_tokens: Option<u64>,
    /// 其中由前缀缓存复用的 token。
    pub cached_tokens: Option<u64>,
}

impl Usage {
    /// 合并不同采样的增量用量。缺报或溢出的列在合计后仍为未知。
    #[must_use]
    pub fn combine(self, other: Self) -> Self {
        let add = |a: Option<u64>, b: Option<u64>| a?.checked_add(b?);
        Self {
            input_tokens: add(self.input_tokens, other.input_tokens),
            output_tokens: add(self.output_tokens, other.output_tokens),
            cached_tokens: add(self.cached_tokens, other.cached_tokens),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Usage;

    #[test]
    fn missing_or_overflowing_counts_do_not_become_zero() {
        let first = Usage {
            input_tokens: Some(80),
            output_tokens: Some(u64::MAX),
            cached_tokens: None,
        };
        let second = Usage {
            input_tokens: Some(20),
            output_tokens: Some(1),
            cached_tokens: Some(0),
        };
        assert_eq!(
            first.combine(second),
            Usage {
                input_tokens: Some(100),
                ..Usage::default()
            }
        );
        assert_eq!(second.combine(second).cached_tokens, Some(0));
    }
}
