//! Yuki Kit 工程工具库（`xtask` 公共内核）。
//!
//! 为各产品与基础库工作区提供统一的：
//! - 子进程执行、诊断与超时清理（[`command`]）；
//! - 工作区路径与 `.toolchain/` 缓存环境解析（[`paths`]）；
//! - `cargo metadata` 元数据解析（[`metadata`]）；
//! - C/C++ 编译数据库读写（[`compile_database`]）；
//! - 数据驱动的 workspace 分层与外部依赖红线检查（[`layering`]）；
//! - 锁定工具的互斥锁、原子暂存与按需安装（[`tools`]）；
//! - Miri、依赖审计与 85% 行覆盖率基线统计（[`diagnostics`]）；
//! - 变更路径与反向依赖闭包的增量验证规划（[`test_scope`]）；
//! - 本机 Rust Git hooks 编译与安装（[`hooks`]）。

#[cfg(any(feature = "llvm", feature = "qt"))]
pub mod assets;
pub mod command;
pub mod compile_database;
pub mod diagnostics;
pub mod directory;
pub mod hooks;
pub mod layering;
pub mod metadata;
pub mod paths;
pub mod test_scope;
pub mod tools;

use std::error::Error;
use std::process::ExitCode;

use crate::paths::Project;
use yuki_platform::process::forwarded_exit_code;

/// `yuki-xtask` 统一结果类型。
pub type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

/// 运行 `cargo fmt --all`（`check = true` 时执行只读检查）。
///
/// # Errors
/// 格式化失败或 `cargo fmt` 无法启动时返回错误。
pub fn run_format(project: &Project, check: bool) -> Result {
    let mut cmd = project.cargo();
    cmd.args(["fmt", "--all"]);
    if check {
        cmd.args(["--", "--check"]);
    }
    command::run(&mut cmd)
}

/// 运行全工作区或指定包的 `cargo clippy --all-targets -- -D warnings`。
///
/// # Errors
/// Clippy 检查失败或无法启动时返回错误。
pub fn run_clippy(project: &Project, packages: &[String], all_features: bool) -> Result {
    let mut cmd = project.cargo();
    cmd.args(["clippy", "--locked"]);
    if packages.is_empty() {
        cmd.arg("--workspace");
    } else {
        for pkg in packages {
            cmd.args(["-p", pkg]);
        }
    }
    if all_features {
        cmd.arg("--all-features");
    }
    cmd.args(["--all-targets", "--", "-D", "warnings"]);
    command::run(&mut cmd)
}

/// 将 `xtask` 顶层错误输出至 stderr 并返回对应的进程退出码。
pub fn report_exit(result: Result) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask 错误：{error}");
            if let Some(failure) = error.downcast_ref::<command::Failure>() {
                return forwarded_exit_code(&failure.status, ExitCode::FAILURE);
            }
            ExitCode::FAILURE
        }
    }
}
