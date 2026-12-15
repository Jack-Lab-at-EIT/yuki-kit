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
/// 子进程标准输入固定为空，即使调用方已配置输入源。
/// 保留 stdout 和 stderr 的继承、文件重定向或丢弃配置。两路均不得使用
/// [Stdio::piped]。本接口不检查输出配置，也不捕获或排空管道，
/// 管道写满会阻塞子进程并导致超时。
///
/// Unix 尝试清理独立进程组，Windows 调用 taskkill 清理进程树。若父进程在清理前
/// 已退出，Windows 可能无法定位仍存活的后代。主动脱离进程组
/// 或进程树的后代由调用方管理。以截止时间前轮询到的退出状态为准，超时后发起清理。
///
/// # Errors
/// 子进程启动、状态查询或等待失败时返回 I/O 错误。超时错误附带清理失败的原因。
pub fn run_with_timeout(command: &mut Command, timeout: Duration) -> io::Result<ExitStatus> {
    run_with_progress(command, timeout, Duration::MAX, |_, _| {})
}

/// 按 [run_with_timeout] 的规则等待，在轮询时向调用者报告子进程 PID 和累计耗时。
///
/// 同样只支持继承、文件重定向或丢弃输出，stdout 和 stderr 均不得使用 [Stdio::piped]。
/// 首次通知在经过 `interval` 后。同步回调耗时计入超时预算，不补发错过的通知。
/// 回调应及时返回，调用方负责格式化进度和阶段信息。
///
/// # Errors
/// 时间间隔为零时不启动进程并返回 `InvalidInput`。其余错误同 [run_with_timeout]。
///
/// # Panics
/// 回调 panic 展开时，先尝试终止并回收进程树，再继续展开。
pub fn run_with_progress(
    command: &mut Command,
    timeout: Duration,
    interval: Duration,
    mut progress: impl FnMut(u32, Duration),
) -> io::Result<ExitStatus> {
    if interval.is_zero() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "progress interval must be positive",
        ));
    }
    let started = Instant::now();
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.stdin(Stdio::null()).spawn()?;
    let pid = child.id();
    let mut next = interval;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        poll_with(&mut child, started, timeout, |elapsed| {
            if elapsed >= next {
                progress(pid, elapsed);
                next = started.elapsed().saturating_add(interval);
            }
        })
    }));
    let status = result.unwrap_or_else(|payload| {
        let _ = stop_process_tree(&mut child);
        std::panic::resume_unwind(payload)
    });
    let error = match status {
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
    poll_with(child, started, timeout, |_| {})
}

fn poll_with(
    child: &mut Child,
    started: Instant,
    timeout: Duration,
    mut running: impl FnMut(Duration),
) -> io::Result<Option<ExitStatus>> {
    loop {
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            return Ok(None);
        }
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        running(elapsed);
        let remaining = timeout.saturating_sub(started.elapsed());
        thread::sleep((remaining / 2).min(Duration::from_millis(10)));
    }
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
    if let Err(kill_error) = child.kill() {
        return check_after_failed_kill(child, kill_error);
    }
    poll_until(child, Instant::now(), timeout)?
        .map(|_| ())
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "process did not exit after kill"))
}

// 子进程可能在查询和终止之间自行退出。再次查询可以回收它，仍在运行时保留原错误。
fn check_after_failed_kill(child: &mut Child, kill_error: io::Error) -> io::Result<()> {
    match child.try_wait() {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(kill_error),
        Err(wait_error) => Err(io::Error::new(
            kill_error.kind(),
            format!("{kill_error}; {wait_error}"),
        )),
    }
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;

    #[cfg(not(miri))]
    const OUTPUT_BYTES: usize = 1024 * 1024;

    #[cfg(not(miri))]
    #[test]
    #[ignore = "由进程测试作为子进程启动"]
    fn process_fixture() {
        match std::env::var("YUKI_PROCESS_FIXTURE").as_deref() {
            Ok("sleep") => thread::sleep(Duration::from_secs(10)),
            Ok("output") => {
                use std::io::Write as _;
                thread::scope(|scope| {
                    scope.spawn(|| assert!(io::stdout().write_all(&vec![1; OUTPUT_BYTES]).is_ok()));
                    assert!(io::stderr().write_all(&vec![2; OUTPUT_BYTES]).is_ok());
                });
                std::process::exit(19);
            }
            Ok("stdin") => {
                use std::io::Read as _;
                // 专用退出码也能识别测试过滤器拼错、子进程未执行夹具的情况。
                if matches!(io::stdin().read(&mut [0]), Ok(0)) {
                    std::process::exit(17);
                }
                std::process::exit(24);
            }
            Ok("success") => {}
            Ok("failure") => std::process::exit(23),
            Err(std::env::VarError::NotPresent) => {}
            _ => panic!("进程夹具模式无效"),
        }
    }

    #[cfg(not(miri))]
    fn fixture(mode: &str) -> io::Result<Command> {
        let mut command = Command::new(std::env::current_exe()?);
        command
            .args(["--ignored", "--exact", "process::tests::process_fixture"])
            .env("YUKI_PROCESS_FIXTURE", mode)
            .stdout(Stdio::null());
        Ok(command)
    }

    #[cfg(not(miri))]
    #[test]
    fn preserves_large_redirected_and_discarded_outputs() -> io::Result<()> {
        use std::fs::{File, read};

        let dir = crate::staging::Staging::temporary()?;
        let stdout = dir.path().join("stdout");
        let stderr = dir.path().join("stderr");
        let timeout = Duration::from_secs(10);
        let mut command = fixture("output")?;
        command
            .stdout(File::create(&stdout)?)
            .stderr(File::create(&stderr)?);
        assert_eq!(run_with_timeout(&mut command, timeout)?.code(), Some(19));
        // 测试框架也可能写入文本，只统计夹具的二进制标记。
        for (path, marker) in [(stdout, 1), (stderr, 2)] {
            let count = read(path)?.into_iter().filter(|&b| b == marker).count();
            assert_eq!(count, OUTPUT_BYTES);
        }
        command.stdout(Stdio::null()).stderr(Stdio::null());
        assert_eq!(run_with_timeout(&mut command, timeout)?.code(), Some(19));
        Ok(())
    }

    #[cfg(not(miri))]
    #[test]
    fn progress_runner_disconnects_configured_stdin() -> io::Result<()> {
        let mut command = fixture("stdin")?;
        // 使用有内容的文件，避免 CI 自身的空输入掩盖错误。
        let input = std::fs::File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))?;
        assert!(input.metadata()?.len() > 0);
        command.stdin(input);
        let status = run_with_progress(
            &mut command,
            Duration::from_secs(5),
            Duration::from_secs(30),
            |_, _| {},
        )?;
        assert_eq!(status.code(), Some(17));
        Ok(())
    }

    #[cfg(not(miri))]
    #[test]
    fn rejects_exit_after_the_deadline() -> io::Result<()> {
        let result = run_with_timeout(&mut fixture("sleep")?, Duration::from_millis(20));
        assert_eq!(
            result.err().map(|error| error.kind()),
            Some(io::ErrorKind::TimedOut)
        );
        Ok(())
    }

    #[cfg(not(miri))]
    #[test]
    fn cleanup_reaps_the_child_and_recognizes_a_racing_exit() -> io::Result<()> {
        let mut command = fixture("sleep")?;
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn()?;
        let failure = check_after_failed_kill(&mut child, io::ErrorKind::PermissionDenied.into());
        let cleanup = stop_process_tree(&mut child);
        assert_eq!(
            failure.err().map(|e| e.kind()),
            Some(io::ErrorKind::PermissionDenied)
        );
        cleanup?;
        // Unix 上未回收的僵尸进程仍有 PID，必须在下一次 try_wait 之前验证。
        #[cfg(unix)]
        assert_reaped(child.id())?;
        check_after_failed_kill(&mut child, io::ErrorKind::NotFound.into())
    }

    #[cfg(all(unix, not(miri)))]
    fn assert_reaped(pid: u32) -> io::Result<()> {
        let status = Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .stderr(Stdio::null())
            .status()?;
        assert!(!status.success(), "子进程 {pid} 仍存在");
        Ok(())
    }

    #[cfg(not(miri))]
    #[test]
    fn timeout_runner_preserves_successful_and_failing_exit_statuses() -> io::Result<()> {
        for (mode, code) in [("success", 0), ("failure", 23)] {
            assert_eq!(
                run_with_timeout(&mut fixture(mode)?, Duration::from_secs(5))?.code(),
                Some(code)
            );
        }
        Ok(())
    }

    #[cfg(not(miri))]
    #[test]
    fn progress_reports_one_child_and_respects_the_deadline() -> io::Result<()> {
        let interval = Duration::from_millis(10);
        let mut updates = Vec::new();
        let started = Instant::now();
        let result = run_with_progress(
            &mut fixture("sleep")?,
            Duration::from_millis(250),
            interval,
            |pid, time| updates.push((pid, time)),
        );
        assert_eq!(
            result.err().map(|error| error.kind()),
            Some(io::ErrorKind::TimedOut)
        );
        // 超时应在夹具自然退出前返回，不能只检查错误类型。
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(updates.len() >= 2);
        assert!(updates[0].0 > 0 && updates[0].1 >= interval);
        #[cfg(unix)]
        assert_reaped(updates[0].0)?;
        assert!(
            updates
                .windows(2)
                .all(|w| w[0].0 == w[1].0 && w[1].1 >= w[0].1 + interval)
        );
        let invalid = run_with_progress(
            &mut fixture("success")?,
            interval,
            Duration::ZERO,
            |_, _| {},
        );
        assert_eq!(
            invalid.err().map(|e| e.kind()),
            Some(io::ErrorKind::InvalidInput)
        );
        Ok(())
    }

    #[cfg(not(miri))]
    #[test]
    fn timeout_runner_returns_spawn_failure() -> io::Result<()> {
        let missing = std::env::temp_dir()
            .join(format!("yuki-platform-missing-{}", std::process::id()))
            .join("no-binary");
        let error = run_with_timeout(&mut Command::new(missing), Duration::from_secs(1))
            .err()
            .ok_or_else(|| io::Error::other("缺失程序不应启动"))?;
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        Ok(())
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
