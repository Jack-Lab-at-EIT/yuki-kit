//! 按厂商组织的有界协议编解码。传输、授权和工具执行归调用方。
pub mod deepseek;
pub mod openai;
mod request;
pub use request::Tool;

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
