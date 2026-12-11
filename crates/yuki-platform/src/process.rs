//! 宿主平台的进程执行与退出状态转换。

use std::io;
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// 启动由调用方负责停止和回收的后台子进程。Windows 下不创建控制台窗口。
pub fn spawn_background(command: &mut Command) -> io::Result<Child> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn()
}

/// 将子进程状态转换为当前进程的退出码。
///
/// 普通退出码保留低 8 位；Unix 信号退出转换为 `128 + signal` 并饱和到 255；
/// 其他无法表示的状态使用调用方提供的回退码。
pub fn forwarded_exit_code(status: &ExitStatus, fallback: ExitCode) -> ExitCode {
    if let Some(code) = status.code() {
        return ExitCode::from((code & 0xff) as u8);
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return ExitCode::from(128u16.saturating_add(signal.max(0) as u16).min(255) as u8);
        }
    }

    fallback
}

/// 在 Unix 上以当前进程替换方式执行命令，在其他平台等待命令结束。
///
/// Unix 替换成功后不会返回；替换失败时返回操作系统错误。其他平台返回子进程状态。
pub fn exec_or_wait(command: &mut Command) -> io::Result<ExitStatus> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(command.exec())
    }
    #[cfg(not(unix))]
    {
        command.status()
    }
}

/// 在给定时间内等待子进程；超时返回 `TimedOut`。
///
/// Unix 会清理独立进程组，Windows 使用系统的进程树清理命令。主动脱离进程组
/// 或进程树的后代由调用方管理。以截止时间前轮询到的退出状态为准，超时后发起清理。
///
/// # Errors
/// 子进程启动、状态查询或等待失败时返回 I/O 错误。超时错误附带清理失败的原因。
pub fn run_with_timeout(command: &mut Command, timeout: Duration) -> io::Result<ExitStatus> {
    let started = Instant::now();
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.stdin(Stdio::null()).spawn()?;
    let error = match poll_until(&mut child, started, timeout) {
        Ok(Some(status)) => return Ok(status),
        Ok(None) => io::Error::new(
            io::ErrorKind::TimedOut,
            format!("process timed out after {timeout:?}"),
        ),
        Err(error) => error,
    };
    match stop_process_tree(&mut child) {
        Ok(()) => Err(error),
        Err(cleanup_error) => Err(io::Error::new(
            error.kind(),
            format!("{error}; process cleanup failed: {cleanup_error}"),
        )),
    }
}

fn poll_until(
    child: &mut Child,
    started: Instant,
    timeout: Duration,
) -> io::Result<Option<ExitStatus>> {
    while let Some(remaining) = timeout.checked_sub(started.elapsed()) {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        thread::sleep((remaining / 2).min(Duration::from_millis(10)));
    }
    Ok(None)
}

fn stop_process_tree(child: &mut Child) -> io::Result<()> {
    let pid = child.id();
    let mut stop = if cfg!(windows) {
        let mut command = Command::new("taskkill.exe");
        command.args(["/F", "/T", "/PID", &pid.to_string()]);
        command
    } else {
        let mut command = Command::new("/bin/kill");
        command.args(["-KILL", "--", &format!("-{pid}")]);
        command
    };
    let cleanup_timeout = Duration::from_secs(2);
    let started = Instant::now();
    let tree_result = stop
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .and_then(
            |mut helper| match poll_until(&mut helper, started, cleanup_timeout) {
                Ok(Some(status)) if status.success() => Ok(()),
                Ok(Some(status)) => Err(io::Error::other(format!(
                    "{} exited with {status}",
                    stop.get_program().to_string_lossy(),
                ))),
                result => {
                    let error = match result {
                        Err(error) => error,
                        Ok(_) => io::Error::new(
                            io::ErrorKind::TimedOut,
                            "process tree cleanup timed out",
                        ),
                    };
                    terminate_and_reap(&mut helper, cleanup_timeout)?;
                    Err(error)
                }
            },
        );

    terminate_and_reap(child, cleanup_timeout)?;
    tree_result
}

fn terminate_and_reap(child: &mut Child, timeout: Duration) -> io::Result<()> {
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    child.kill()?;
    poll_until(child, Instant::now(), timeout)?
        .map(|_| ())
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "process did not exit after kill"))
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;

    #[cfg(all(unix, not(miri)))]
    #[test]
    fn rejects_exit_after_the_deadline() {
        let mut command = Command::new("/bin/sleep");
        command.arg("0.02");

        let result = run_with_timeout(&mut command, Duration::from_millis(2));
        assert_eq!(
            result.err().map(|error| error.kind()),
            Some(io::ErrorKind::TimedOut)
        );
    }

    #[cfg(unix)]
    #[test]
    fn forwards_a_regular_exit_status() {
        use std::os::unix::process::ExitStatusExt;
        let status = ExitStatus::from_raw(259 << 8);
        assert_eq!(
            forwarded_exit_code(&status, ExitCode::from(9)),
            ExitCode::from(3)
        );
    }

    #[cfg(windows)]
    #[test]
    fn forwards_the_low_byte_of_a_windows_exit_status() {
        use std::os::windows::process::ExitStatusExt;
        assert_eq!(
            forwarded_exit_code(&ExitStatus::from_raw(259), ExitCode::from(9)),
            ExitCode::from(3)
        );
    }

    #[cfg(unix)]
    #[test]
    fn converts_signal_status_to_shell_convention() {
        use std::os::unix::process::ExitStatusExt;
        let status = ExitStatus::from_raw(15);
        assert_eq!(
            forwarded_exit_code(&status, ExitCode::from(9)),
            ExitCode::from(143)
        );
    }
}
