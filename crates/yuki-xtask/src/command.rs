//! 执行子进程并保留退出状态、超时清理与诊断输出。

use std::fmt;
use std::process::{Command, ExitStatus, Output};
use std::time::Duration;

use crate::Result;

/// 子进程以非零状态退出时的结构化失败信息。
#[derive(Debug)]
pub struct Failure {
    /// 子进程原始退出状态，可供顶层透传退出码。
    pub status: ExitStatus,
    command: String,
    diagnostic: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} failed ({}){}",
            self.command, self.status, self.diagnostic
        )
    }
}

impl std::error::Error for Failure {}

fn description(command: &Command) -> String {
    let arguments = command.get_args().collect::<Vec<_>>();
    format!("{:?} {arguments:?}", command.get_program())
}

fn require_success(command: &Command, status: ExitStatus, diagnostic: String) -> Result {
    if status.success() {
        return Ok(());
    }
    Err(Box::new(Failure {
        status,
        command: description(command),
        diagnostic,
    }))
}

/// 透传 stdio 运行子进程并要求成功退出。
///
/// # Errors
/// 子进程无法启动或退出码非零时返回错误。
pub fn run(command: &mut Command) -> Result {
    let status = command
        .status()
        .map_err(|error| format!("Could not start {}: {error}", description(command)))?;
    require_success(command, status, String::new())
}

/// 捕获 stdout/stderr 运行子进程并要求成功退出。
///
/// # Errors
/// 子进程无法启动或退出码非零时返回包含输出诊断的错误。
pub fn output(command: &mut Command) -> Result<Output> {
    let output = command
        .output()
        .map_err(|error| format!("Could not start {}: {error}", description(command)))?;
    if !output.status.success() {
        require_success(
            command,
            output.status,
            format!(
                "\n{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        )?;
    }
    Ok(output)
}

/// 在给定超时内运行子进程；超时时清理进程组或进程树并返回错误。
///
/// # Errors
/// 子进程启动失败、超时或退出码非零时返回错误。
pub fn timed(command: &mut Command, timeout: Duration) -> Result {
    let status = yuki_platform::process::run_with_timeout(command, timeout)
        .map_err(|error| format!("{}: {error}", description(command)))?;
    require_success(command, status, String::new())
}
