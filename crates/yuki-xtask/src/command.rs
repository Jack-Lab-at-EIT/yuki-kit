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
    label: String,
    captured: Option<Output>,
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} failed ({})", self.label, self.status)?;
        if let Some(output) = &self.captured {
            write!(
                formatter,
                "\n{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for Failure {}

impl Failure {
    /// 返回捕获模式的原始输出；透传模式没有捕获数据。
    pub fn captured_output(&self) -> Option<&Output> {
        self.captured.as_ref()
    }
}

fn description(command: &Command) -> String {
    let arguments = command.get_args().collect::<Vec<_>>();
    format!("{:?} {arguments:?}", command.get_program())
}

fn diagnostic_label(command: &Command, label: Option<&str>) -> String {
    label.map_or_else(|| description(command), str::to_owned)
}

fn failure(
    label: String,
    status: ExitStatus,
    captured: Option<Output>,
) -> Box<dyn std::error::Error> {
    Box::new(Failure {
        status,
        label,
        captured,
    })
}

/// 透传 stdio 运行子进程并要求成功退出，诊断使用可执行文件和参数。
///
/// # Errors
/// 子进程无法启动或退出码非零时返回错误。
pub fn run(command: &mut Command) -> Result {
    run_with_label(command, None)
}

/// 透传 stdio，错误使用调用方标签。标签替代命令行的诊断展示。
///
/// # Errors
/// 子进程无法启动或退出码非零时返回错误。
pub fn run_named(command: &mut Command, label: &str) -> Result {
    run_with_label(command, Some(label))
}

fn run_with_label(command: &mut Command, label: Option<&str>) -> Result {
    let status = command.status().map_err(|error| {
        format!(
            "Could not start {}: {error}",
            diagnostic_label(command, label)
        )
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(failure(diagnostic_label(command, label), status, None))
    }
}

/// 捕获 stdout/stderr 并要求成功退出，诊断使用可执行文件和参数。
///
/// # Errors
/// 子进程无法启动或退出码非零时返回错误；非零退出保留原始输出。
pub fn output(command: &mut Command) -> Result<Output> {
    output_with_label(command, None)
}

/// 捕获 stdout/stderr，错误使用调用方标签。调用方可以忽略成功输出。
///
/// # Errors
/// 子进程无法启动或退出码非零时返回错误；非零退出保留原始输出。
pub fn output_named(command: &mut Command, label: &str) -> Result<Output> {
    output_with_label(command, Some(label))
}

fn output_with_label(command: &mut Command, label: Option<&str>) -> Result<Output> {
    let output = command.output().map_err(|error| {
        format!(
            "Could not start {}: {error}",
            diagnostic_label(command, label)
        )
    })?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(failure(
            diagnostic_label(command, label),
            output.status,
            Some(output),
        ))
    }
}

/// 在给定超时内运行子进程；超时时清理进程组或进程树并返回错误。
/// 两路输出只允许继承、重定向到文件或丢弃，禁止配置管道。
///
/// # Errors
/// 子进程启动失败、超时或退出码非零时返回错误。
pub fn timed(command: &mut Command, timeout: Duration) -> Result {
    let status = yuki_platform::process::run_with_timeout(command, timeout)
        .map_err(|error| format!("{}: {error}", description(command)))?;
    if status.success() {
        Ok(())
    } else {
        Err(failure(description(command), status, None))
    }
}

#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;
    use std::io::{self, Write};

    const MODE: &str = "YUKI_COMMAND_TEST_MODE";

    #[test]
    #[ignore = "入口由父测试作为子进程运行"]
    fn command_fixture() -> io::Result<()> {
        match std::env::var(MODE).as_deref() {
            Ok("success") => io::stdout().write_all(b"captured stdout"),
            Ok("fail") => {
                io::stdout().write_all(b"captured stdout\xff")?;
                io::stderr().write_all(b"captured stderr")?;
                std::process::exit(23);
            }
            _ => Ok(()),
        }
    }

    fn fixture(mode: &str) -> Result<Command> {
        let mut command = Command::new(std::env::current_exe()?);
        command
            .args([
                "--exact",
                "command::tests::command_fixture",
                "--ignored",
                "--nocapture",
            ])
            .env(MODE, mode);
        Ok(command)
    }

    #[test]
    fn named_capture_preserves_output_and_exit_status() -> Result {
        let label = "检查编译数据库";
        let success = output_named(&mut fixture("success")?, label)?;
        assert!(
            success
                .stdout
                .windows(15)
                .any(|bytes| bytes == b"captured stdout")
        );

        let error = output_named(&mut fixture("fail")?, label)
            .err()
            .ok_or("accepted failing child")?;
        let failure = error.downcast_ref::<Failure>().ok_or("lost exit status")?;
        let captured = failure.captured_output().ok_or("lost captured output")?;
        assert_eq!(failure.status.code(), Some(23));
        assert!(captured.stdout.ends_with(b"captured stdout\xff"));
        assert_eq!(captured.stderr, b"captured stderr");
        assert!(failure.to_string().contains(label));
        assert!(failure.to_string().contains("captured stderr"));
        Ok(())
    }

    #[test]
    fn named_run_accepts_success_and_labels_failures() -> Result {
        let label = "运行验证工具";
        let mut success = fixture("success")?;
        success.stdout(std::process::Stdio::null());
        run_named(&mut success, label)?;
        let mut failure_command = fixture("fail")?;
        failure_command
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let error = run_named(&mut failure_command, label)
            .err()
            .ok_or("accepted failing child")?;
        let failure = error.downcast_ref::<Failure>().ok_or("lost exit status")?;
        assert_eq!(failure.status.code(), Some(23));
        assert!(failure.captured_output().is_none());
        assert!(failure.to_string().contains(label));

        let mut missing = Command::new(std::env::current_exe()?.join("not-an-executable"));
        for result in [
            run_named(&mut missing, label),
            output_named(&mut missing, label).map(drop),
        ] {
            let error = result.err().ok_or("started a nonexistent executable")?;
            assert!(error.to_string().contains(label));
            assert!(!error.to_string().contains("not-an-executable"));
        }
        Ok(())
    }
}
