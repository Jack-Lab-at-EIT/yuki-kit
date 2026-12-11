//! 进程级崩溃记录（047）：先向 stderr 与预打开的日志文件写出信号或
//! Windows SEH 异常码及 PID，再尝试 POSIX 回溯。POSIX 恢复默认处置并
//! 重发信号；Windows 继续默认异常处置，保留系统诊断与原始退出语义。
//!
//! 手写 unsafe 限于本模块的系统 FFI；调用方使用安全安装入口。
//!
//! 安全取舍：write/fd 操作为 async-signal-safe；backtrace* 会调用分配器，
//! 非严格安全——崩溃点位于分配器内时回溯可能缺失或阻塞。日志句柄与路径
//! 字节在安装时准备并常驻进程生命周期；除 best-effort 回溯外，POSIX
//! 处理器不解析路径、不分配内存。

#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};

struct CrashLog {
    file: std::fs::File,
    path: PathBuf,
    log_line: std::ffi::CString,
    prefix: std::ffi::CString,
}

/// 当前完整输出快照；旧快照在进程退出前不释放，供异步处理器安全读取。
static CRASH_LOG: AtomicPtr<CrashLog> = AtomicPtr::new(std::ptr::null_mut());
/// 串行化安装、状态发布和处理器注册；崩溃回调绝不获取此锁。
static INSTALL_LOCK: Mutex<()> = Mutex::new(());

/// 触发日志落地的崩溃信号集合（顺序即文档顺序）。
#[cfg(unix)]
const CRASH_SIGNALS: [libc::c_int; 6] = [
    libc::SIGSEGV,
    libc::SIGBUS,
    libc::SIGFPE,
    libc::SIGILL,
    libc::SIGABRT,
    libc::SIGTRAP,
];

// libc execinfo 接口；调用约束见 write_backtrace。
#[cfg(unix)]
unsafe extern "C" {
    fn backtrace(buffer: *mut *mut libc::c_void, size: libc::c_int) -> libc::c_int;
    fn backtrace_symbols_fd(buffer: *const *mut libc::c_void, size: libc::c_int, fd: libc::c_int);
}

/// 仅 async-signal-safe 操作：write 与手动整数格式化（不分配、不用
/// snprintf）。
#[cfg(unix)]
fn write_all(fd: i32, data: &[u8]) {
    let mut pointer = data.as_ptr();
    let mut remaining = data.len();
    // SAFETY: pointer/remaining 始终指向调用方提供的缓冲区内部，循环由
    // remaining 收敛；libc::write 为 async-signal-safe。
    unsafe {
        while remaining > 0 {
            let written = libc::write(fd, pointer.cast(), remaining);
            if written <= 0 {
                return;
            }
            let written = written as usize;
            pointer = pointer.add(written);
            remaining -= written;
        }
    }
}

#[cfg(unix)]
fn write_text(fd: i32, text: &str) {
    write_all(fd, text.as_bytes());
}

/// 在栈上格式化整数，供日志文件与 stderr 共用。
#[cfg(unix)]
fn write_number(fd: i32, mut value: u64) {
    let mut buffer = [0u8; 24];
    let mut at = buffer.len();
    loop {
        at -= 1;
        buffer[at] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    write_all(fd, &buffer[at..]);
}

#[cfg(unix)]
fn signal_name(signal: libc::c_int) -> &'static str {
    match signal {
        libc::SIGSEGV => "SIGSEGV",
        libc::SIGBUS => "SIGBUS",
        libc::SIGFPE => "SIGFPE",
        libc::SIGILL => "SIGILL",
        libc::SIGABRT => "SIGABRT",
        libc::SIGTRAP => "SIGTRAP",
        _ => "UNKNOWN",
    }
}

/// 写出崩溃标识和回溯。不恢复默认处置、不重发信号，便于测试覆盖
/// 记录路径；真正的信号处理器在记录后仍按原语义终止进程。
#[cfg(unix)]
fn record_crash(signal: libc::c_int) {
    let snapshot = CRASH_LOG.load(Ordering::Acquire);
    record_crash_snapshot(snapshot, signal, true);
}

#[cfg(unix)]
fn record_crash_snapshot(snapshot: *mut CrashLog, signal: libc::c_int, include_backtrace: bool) {
    let log = if snapshot.is_null() {
        None
    } else {
        // SAFETY: 仅发布已完整构造并泄露的不可变快照，发布后直到进程退出都不释放。
        Some(unsafe { &*snapshot })
    };
    let log_fd = log.map_or(-1, |log| log.file.as_raw_fd());
    if let Some(log) = log {
        write_all(log_fd, log.prefix.as_bytes());
        write_text(log_fd, signal_name(signal));
        write_text(log_fd, " pid=");
        write_number(log_fd, u64::from(std::process::id()));
        write_text(log_fd, "\n");
    }
    if let Some(log) = log {
        write_all(libc::STDERR_FILENO, log.prefix.as_bytes());
    }
    write_text(libc::STDERR_FILENO, signal_name(signal));
    write_text(libc::STDERR_FILENO, " pid=");
    write_number(libc::STDERR_FILENO, u64::from(std::process::id()));
    if let Some(log) = log {
        write_all(libc::STDERR_FILENO, log.log_line.as_bytes());
    }
    // 回溯可能触发分配器；两个目的地的基本记录必须先写出。
    if include_backtrace && log_fd >= 0 {
        write_backtrace(log_fd);
    }
    if include_backtrace {
        write_backtrace(libc::STDERR_FILENO);
    }
}

#[cfg(unix)]
extern "C" fn crash_handler(signal: libc::c_int) {
    record_crash(signal);
    // SAFETY: 恢复默认处置后重发同一信号，保持 .ips 崩溃报告与内核退出
    // 语义；signal/raise 均为 async-signal-safe。
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
    }
}

#[cfg(unix)]
fn write_backtrace(fd: i32) {
    // SAFETY: backtrace/backtrace_symbols_fd 会分配内存，非严格
    // async-signal-safe——崩溃点在分配器内时可能无回溯或阻塞；
    // buffer 为本栈帧上的定长数组，fd 为预打开日志或标准错误。
    unsafe {
        let mut buffer = [std::ptr::null_mut::<libc::c_void>(); 64];
        let count = backtrace(buffer.as_mut_ptr(), 64);
        if count > 0 {
            write_text(fd, "backtrace(unsymbolized; 符号对照见 .ips):\n");
            backtrace_symbols_fd(buffer.as_ptr(), count, fd);
        }
    }
}

/// 安装处理器并创建日志文件；log_dir 为空时使用系统临时目录。返回日志
/// 路径。应用标识仅允许 ASCII 字母、数字、连字符和下划线；重复安装按安装锁
/// 的顺序替换完整快照。安装失败不影响已发布快照，正在执行的回调继续使用其
/// 读取的旧快照。
///
/// # Errors
/// 日志目录创建失败、日志文件打开失败或应用标识包含不允许的字符。
#[cfg(unix)]
pub fn install_crash_handler(log_dir: &str, application: &str) -> std::io::Result<PathBuf> {
    let _install = INSTALL_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    validate_application(application)?;
    let dir = if log_dir.is_empty() {
        std::env::temp_dir()
    } else {
        PathBuf::from(log_dir)
    };
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{application}-crash-{}.log", std::process::id()));
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    let log_line = std::ffi::CString::new(format!(" log={}\n", path.display()))
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "日志路径包含 NUL"))?;
    let prefix = std::ffi::CString::new(format!("{application} crash: "))
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "无效应用标识"))?;
    let snapshot = Box::into_raw(Box::new(CrashLog {
        file,
        path: path.clone(),
        log_line,
        prefix,
    }));
    // SAFETY: 已完整构造的快照泄露且保持不可变；Release 与回调 Acquire 配对，
    // 一次发布同时提供路径、输出字节和仍打开的文件句柄。
    CRASH_LOG.store(snapshot, Ordering::Release);
    for signal in CRASH_SIGNALS {
        // SAFETY: 注册进程级崩溃处理器；signal()（BSD 语义）保持处理器安装，
        // 处理器内部恢复默认处置并重发，保留系统崩溃报告链路。
        unsafe {
            libc::signal(
                signal,
                crash_handler as extern "C" fn(libc::c_int) as usize as libc::sighandler_t,
            );
        }
    }
    Ok(path)
}

#[cfg(windows)]
const STD_ERROR_HANDLE: u32 = 0xffff_fff4;

// Win32 ABI 布局；只读取异常码，保留完整记录以准确表达系统提供的类型。
#[cfg(windows)]
#[repr(C)]
struct ExceptionRecord {
    code: u32,
    flags: u32,
    record: *const ExceptionRecord,
    address: *const std::ffi::c_void,
    parameter_count: u32,
    information: [usize; 15],
}

#[cfg(windows)]
#[repr(C)]
struct ExceptionPointers {
    record: *const ExceptionRecord,
    context: *const std::ffi::c_void,
}

#[cfg(windows)]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> *mut std::ffi::c_void;
    fn SetUnhandledExceptionFilter(
        filter: Option<unsafe extern "system" fn(*const ExceptionPointers) -> i32>,
    ) -> Option<unsafe extern "system" fn(*const ExceptionPointers) -> i32>;
    fn WriteFile(
        handle: *mut std::ffi::c_void,
        buffer: *const std::ffi::c_void,
        bytes_to_write: u32,
        bytes_written: *mut u32,
        overlapped: *mut std::ffi::c_void,
    ) -> i32;
}

#[cfg(windows)]
fn write_all_windows(handle: *mut std::ffi::c_void, mut data: &[u8]) {
    if handle.is_null() {
        return;
    }
    while !data.is_empty() {
        let chunk_len = data.len().min(u32::MAX as usize) as u32;
        let mut written = 0u32;
        // SAFETY: handle 来自安装期常驻的文件句柄或 Windows 标准错误句柄；
        // buffer/长度指向仍存活的当前切片，overlapped 为空表示同步写出。
        let success = unsafe {
            WriteFile(
                handle,
                data.as_ptr().cast(),
                chunk_len,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        if success == 0 || written == 0 {
            return;
        }
        data = &data[written as usize..];
    }
}

#[cfg(windows)]
fn write_number_windows(handle: *mut std::ffi::c_void, mut value: u64) {
    let mut buffer = [0u8; 24];
    let mut at = buffer.len();
    loop {
        at -= 1;
        buffer[at] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    write_all_windows(handle, &buffer[at..]);
}

#[cfg(windows)]
fn write_exception_code_windows(handle: *mut std::ffi::c_void, mut code: u32) {
    let mut buffer = *b"0x00000000";
    for at in (2..buffer.len()).rev() {
        buffer[at] = b"0123456789ABCDEF"[(code & 0xf) as usize];
        code >>= 4;
    }
    write_all_windows(handle, &buffer);
}

#[cfg(windows)]
fn write_windows_header(handle: *mut std::ffi::c_void, code: Option<u32>) {
    write_all_windows(handle, b"Windows SEH code=");
    if let Some(code) = code {
        write_exception_code_windows(handle, code);
    } else {
        write_all_windows(handle, b"UNKNOWN");
    }
    write_all_windows(handle, b" pid=");
    write_number_windows(handle, u64::from(std::process::id()));
}

#[cfg(windows)]
unsafe extern "system" fn windows_exception_handler(exception: *const ExceptionPointers) -> i32 {
    // SAFETY: Windows 回调期间提供有效异常记录；空指针仅作为防御性路径。
    let code = unsafe {
        exception
            .as_ref()
            .and_then(|p| p.record.as_ref())
            .map(|r| r.code)
    };
    let snapshot = CRASH_LOG.load(Ordering::Acquire);
    let log = if snapshot.is_null() {
        None
    } else {
        // SAFETY: Release 只发布已构造且永久保留的不可变快照。
        Some(unsafe { &*snapshot })
    };
    if let Some(log) = log {
        let handle = log.file.as_raw_handle().cast();
        write_all_windows(handle, log.prefix.as_bytes());
        write_windows_header(handle, code);
        write_all_windows(handle, b"\n");
    }
    // SAFETY: 未处理异常回调期间 Windows 提供标准错误句柄。
    let stderr = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
    if let Some(log) = log {
        write_all_windows(stderr, log.prefix.as_bytes());
        write_windows_header(stderr, code);
        write_all_windows(stderr, log.log_line.as_bytes());
    } else {
        write_windows_header(stderr, code);
    }
    0
}

/// Windows 不使用 POSIX 信号；注册最小 SEH 顶层过滤器，写出信号等价的
/// 进程级异常记录后继续交给 WER。日志文件仍在安装期预创建并常驻打开。
///
/// 应用标识仅允许 ASCII 字母、数字、连字符和下划线；重复安装按安装锁顺序
/// 替换快照。失败安装不影响当前配置，已开始的异常回调继续使用旧快照。
///
/// # Errors
/// 日志目录创建失败、日志文件打开失败或应用标识包含不允许的字符。
#[cfg(windows)]
pub fn install_crash_handler(log_dir: &str, application: &str) -> std::io::Result<PathBuf> {
    let _install = INSTALL_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    validate_application(application)?;
    let dir = if log_dir.is_empty() {
        std::env::temp_dir()
    } else {
        PathBuf::from(log_dir)
    };
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{application}-crash-{}.log", std::process::id()));
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    let log_line = std::ffi::CString::new(format!(" log={}\n", path.display()))
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "日志路径包含 NUL"))?;
    let prefix = std::ffi::CString::new(format!("{application} crash: "))
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "无效应用标识"))?;
    let snapshot = Box::into_raw(Box::new(CrashLog {
        file,
        path: path.clone(),
        log_line,
        prefix,
    }));
    // SAFETY: 快照不可变且永久保留；Acquire 回调可安全读取文件句柄和字节。
    CRASH_LOG.store(snapshot, Ordering::Release);
    // SAFETY: 注册顶层过滤器；返回 0 保留默认 WER/minidump 处置。
    unsafe {
        SetUnhandledExceptionFilter(Some(windows_exception_handler));
    }
    Ok(path)
}

/// 当前崩溃日志路径（未安装返回 None）。
#[must_use]
pub fn crash_log_path() -> Option<PathBuf> {
    let snapshot = CRASH_LOG.load(Ordering::Acquire);
    if snapshot.is_null() {
        return None;
    }
    // SAFETY: 已发布快照进程生命周期内不释放。
    Some(unsafe { &*snapshot }.path.clone())
}

fn validate_application(application: &str) -> std::io::Result<()> {
    if application.is_empty()
        || !application
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "应用标识只能包含 ASCII 字母、数字、连字符和下划线",
        ));
    }
    Ok(())
}

// Miri 不支持子进程/信号与 Win32 FFI 等进程边界调用；这些测试只在真实平台
// 执行（032 Miri 边界登记），Miri 下仍编译 crash 模块本体。
#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;

    /// 记录与安装都改进程级 fd；并行测试会互相覆盖。
    #[cfg(unix)]
    fn lock_crash_state() -> std::sync::MutexGuard<'static, ()> {
        static TEST_LOCK: Mutex<()> = Mutex::new(());
        TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// 使用全新进程触发崩溃，避免污染父测试进程的处理器及退出状态。
    #[cfg(any(unix, windows))]
    #[test]
    fn handler_logs_crash_and_preserves_exit() -> std::io::Result<()> {
        use std::process::{Command, Stdio};

        let dir =
            std::env::temp_dir().join(format!("yuki-platform-crash-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let child = Command::new(std::env::current_exe()?)
            .args([
                "--ignored",
                "--exact",
                "crash::tests::crash_subprocess_entry",
                "--nocapture",
            ])
            .env("PANTA_CRASH_TEST_DIR", &dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let pid = child.id();
        let output = child.wait_with_output()?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(output.status.signal(), Some(libc::SIGSEGV), "{stderr}");
        }
        #[cfg(windows)]
        assert_eq!(
            output.status.code().map(|code| code as u32),
            Some(0xc000_0005),
            "{stderr}"
        );
        let path = dir.join(format!("panta-native-crash-{pid}.log"));
        let content = std::fs::read_to_string(&path)?;
        #[cfg(unix)]
        let header = format!("panta-native crash: SIGSEGV pid={pid}");
        #[cfg(windows)]
        let header = format!("panta-native crash: Windows SEH code=0xC0000005 pid={pid}");
        assert_eq!(content.lines().next(), Some(header.as_str()), "{content}");
        assert!(
            stderr.starts_with(&format!("{header} log={}\n", path.display())),
            "{stderr}"
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    #[ignore = "Controlled crash child; handler_logs_crash_and_preserves_exit launches this explicitly"]
    fn crash_subprocess_entry() -> std::io::Result<()> {
        let dir = std::env::var("PANTA_CRASH_TEST_DIR")
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
        let path = install_crash_handler(&dir, "panta-native")?;
        assert_eq!(crash_log_path().as_deref(), Some(path.as_path()));
        #[cfg(unix)]
        // SAFETY: 此测试仅在独立子进程、日志已安装后触发；信号处理器应恢复
        // 默认处置并以同一信号终止。_exit(77) 标识信号意外返回的失败路径。
        unsafe {
            libc::raise(libc::SIGSEGV);
            libc::_exit(77);
        }
        #[cfg(windows)]
        {
            // 仅抑制测试子进程的 WER 界面，保留系统异常终止路径，避免 CI 弹窗等待。
            // SAFETY: FFI 参数为文档定义的 NO_UI 标志与无附加参数的非连续异常；
            // 此入口已通过显式环境变量确认运行在独立测试子进程。
            unsafe {
                const WER_FAULT_REPORTING_NO_UI: u32 = 32;
                let result = WerSetFlags(WER_FAULT_REPORTING_NO_UI);
                assert!(result >= 0, "WerSetFlags failed: {result:#x}");
                RaiseException(0xc000_0005, 1, 0, std::ptr::null());
            }
            std::process::exit(77);
        }
    }

    #[cfg(windows)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn WerSetFlags(flags: u32) -> i32;
        fn RaiseException(code: u32, flags: u32, count: u32, arguments: *const usize);
    }

    #[cfg(unix)]
    #[test]
    fn formatting_helpers_write_expected_bytes() -> std::io::Result<()> {
        let path = std::env::temp_dir().join(format!(
            "yuki-platform-crash-format-test-{}",
            std::process::id()
        ));
        let file = std::fs::File::create(&path)?;
        let fd = file.as_raw_fd();
        write_text(fd, "prefix:");
        write_number(fd, 0);
        write_text(fd, ",");
        write_number(fd, 42);
        write_text(fd, ",");
        write_number(fd, u64::MAX);
        drop(file);
        let content = std::fs::read_to_string(&path)?;
        assert_eq!(content, format!("prefix:0,42,{}", u64::MAX));
        assert_eq!(signal_name(libc::SIGSEGV), "SIGSEGV");
        assert_eq!(signal_name(libc::SIGBUS), "SIGBUS");
        assert_eq!(signal_name(libc::SIGFPE), "SIGFPE");
        assert_eq!(signal_name(libc::SIGILL), "SIGILL");
        assert_eq!(signal_name(libc::SIGABRT), "SIGABRT");
        assert_eq!(signal_name(libc::SIGTRAP), "SIGTRAP");
        assert_eq!(signal_name(-1), "UNKNOWN");
        write_all(-1, b"ignored");
        std::fs::remove_file(path)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn record_crash_writes_log_without_terminating() -> std::io::Result<()> {
        let _guard = lock_crash_state();
        let path =
            std::env::temp_dir().join(format!("yuki-platform-crash-record-{}", std::process::id()));
        let file = std::fs::File::create(&path)?;
        let prefix = std::ffi::CString::new("panta-native crash: ")
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
        let log_line = std::ffi::CString::new(" log=/tmp/panta-record\n")
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
        let snapshot = Box::into_raw(Box::new(CrashLog {
            file,
            path: path.clone(),
            log_line,
            prefix,
        }));
        let previous = CRASH_LOG.swap(snapshot, Ordering::AcqRel);
        record_crash(libc::SIGBUS);
        CRASH_LOG.store(previous, Ordering::Release);
        let content = std::fs::read_to_string(&path)?;
        let header = format!("panta-native crash: SIGBUS pid={}\n", std::process::id());
        assert!(content.starts_with(&header), "{content}");
        assert!(
            content.contains("backtrace(unsymbolized; 符号对照见 .ips):\n"),
            "{content}"
        );
        std::fs::remove_file(path)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn install_rejects_unusable_directory_and_accepts_empty_dir() -> std::io::Result<()> {
        let _guard = lock_crash_state();
        let root = std::env::temp_dir().join(format!(
            "yuki-platform-crash-install-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root)?;
        let blocking = root.join("not-a-directory");
        std::fs::File::create(&blocking)?;
        let blocking_text = blocking.to_str().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "临时路径不是 UTF-8")
        })?;
        let failed = install_crash_handler(blocking_text, "panta-native");
        assert!(failed.is_err(), "{failed:?}");

        let installed = install_crash_handler("", "panta-native")?;
        assert!(installed.is_file(), "{}", installed.display());
        assert_eq!(crash_log_path().as_deref(), Some(installed.as_path()));
        for signal in CRASH_SIGNALS {
            // SAFETY: 测试结束恢复默认处置，避免后续用例继承本进程处理器。
            unsafe {
                libc::signal(signal, libc::SIG_DFL);
            }
        }
        std::fs::remove_file(&installed)?;
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn install_uses_configured_application_stem() -> std::io::Result<()> {
        let _guard = lock_crash_state();
        let root =
            std::env::temp_dir().join(format!("yuki-platform-crash-name-{}", std::process::id()));
        std::fs::create_dir_all(&root)?;
        let root_text = root.to_string_lossy();
        let path = install_crash_handler(&root_text, "solver_worker-2")?;
        let expected = format!("solver_worker-2-crash-{}.log", std::process::id());
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some(expected.as_str())
        );
        assert_eq!(
            validate_application("../bad").unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
        for signal in CRASH_SIGNALS {
            // SAFETY: 测试结束恢复默认处置，避免后续用例继承本进程处理器。
            unsafe {
                libc::signal(signal, libc::SIG_DFL);
            }
        }
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn crash_uses_one_matching_configuration_snapshot() -> std::io::Result<()> {
        let _guard = lock_crash_state();
        let previous = CRASH_LOG.load(Ordering::Acquire);
        let root =
            std::env::temp_dir().join(format!("yuki-platform-crash-pair-{}", std::process::id()));
        let first = root.join("first");
        let second = root.join("second");
        std::fs::create_dir_all(&first)?;
        std::fs::create_dir_all(&second)?;
        let first_path = install_crash_handler(
            first
                .to_str()
                .ok_or_else(|| std::io::Error::other("non-UTF-8 fixture"))?,
            "first_app",
        )?;
        let first_snapshot = CRASH_LOG.load(Ordering::Acquire);
        let second_path = install_crash_handler(
            second
                .to_str()
                .ok_or_else(|| std::io::Error::other("non-UTF-8 fixture"))?,
            "second_app",
        )?;
        assert_eq!(crash_log_path().as_deref(), Some(second_path.as_path()));
        let second_snapshot = CRASH_LOG.load(Ordering::Acquire);
        // 模拟回调在重新安装前已读到旧快照，但在重新安装后才写出记录。
        record_crash_snapshot(first_snapshot, libc::SIGBUS, false);
        record_crash_snapshot(second_snapshot, libc::SIGBUS, false);
        // 恢复测试前状态；新快照仍保持泄露，避免异步读者悬空。
        CRASH_LOG.store(previous, Ordering::Release);
        for signal in CRASH_SIGNALS {
            // SAFETY: 测试结束恢复默认处置，避免后续用例继承本进程处理器。
            unsafe {
                libc::signal(signal, libc::SIG_DFL);
            }
        }
        let first_content = std::fs::read_to_string(&first_path)?;
        let second_content = std::fs::read_to_string(&second_path)?;
        for (application, content) in [("first_app", first_content), ("second_app", second_content)]
        {
            assert!(
                content.starts_with(&format!(
                    "{application} crash: SIGBUS pid={}",
                    std::process::id()
                )),
                "{content}"
            );
        }
        std::fs::remove_dir_all(root)?;
        Ok(())
    }
}
