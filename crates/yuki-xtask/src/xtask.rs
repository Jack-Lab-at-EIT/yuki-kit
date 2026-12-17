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
pub mod native_build;
#[cfg(feature = "native-test-scope")]
pub mod native_test_scope;
pub mod paths;
pub mod test_scope;
#[cfg(feature = "tidy-cache")]
pub mod tidy_cache;
pub mod tools;

use std::error::Error;
use std::process::{Command, ExitCode};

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
    select_packages(&mut cmd, packages);
    if all_features {
        cmd.arg("--all-features");
    }
    cmd.args(["--all-targets", "--", "-D", "warnings"]);
    command::run(&mut cmd)
}

/// 在锁定依赖下对工作区（空列表）或指定包执行默认 feature Clippy。
/// 对选中的 `all_features_packages` 成员逐包追加全 feature 检查。
///
/// # Errors
/// 包名非法、无法启动 Cargo 或任一检查失败时返回错误。
pub fn run_clippy_locked(
    project: &Project,
    packages: &[String],
    all_features_packages: &[&str],
) -> Result {
    let features = feature_checks(packages, all_features_packages)?;
    run_clippy(project, packages, false)?;
    for package in features {
        run_clippy(project, &[package.to_owned()], true)?;
    }
    Ok(())
}

/// 在锁定依赖下先检查基准目标，再执行默认 feature 测试。空列表表示整个工作区。
/// 对选中的 `all_features_packages` 成员逐包追加全 feature 测试，避免包间 feature 统一。
///
/// # Errors
/// 包名非法、无法启动 Cargo 或任一检查和测试失败时返回错误，后续步骤不再执行。
pub fn run_rust_tests_locked(
    project: &Project,
    packages: &[String],
    all_features_packages: &[&str],
) -> Result {
    let features = feature_checks(packages, all_features_packages)?;
    for args in [
        &["check", "--locked", "--benches"][..],
        &["test", "--locked"],
    ] {
        let mut cmd = project.cargo();
        select_packages(cmd.args(args), packages);
        command::run(&mut cmd)?;
    }
    for package in features {
        command::run(
            project
                .cargo()
                .args(["test", "--locked", "-p", package, "--all-features"]),
        )?;
    }
    Ok(())
}

fn select_packages(cmd: &mut Command, packages: &[String]) {
    if packages.is_empty() {
        cmd.arg("--workspace");
    } else {
        for pkg in packages {
            cmd.args(["-p", pkg]);
        }
    }
}

fn feature_checks<'a>(
    packages: &[String],
    all_features_packages: &[&'a str],
) -> Result<Vec<&'a str>> {
    for name in packages
        .iter()
        .map(String::as_str)
        .chain(all_features_packages.iter().copied())
    {
        if name.is_empty()
            || name.starts_with('-')
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!("无效的 Cargo 包名：{name:?}").into());
        }
    }
    let mut features = Vec::new();
    for &name in all_features_packages {
        if (packages.is_empty() || packages.iter().any(|pkg| pkg == name))
            && !features.contains(&name)
        {
            features.push(name);
        }
    }
    Ok(features)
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

#[cfg(test)]
mod tests {
    use super::feature_checks;

    #[test]
    fn feature_checks_follow_selection_and_reject_package_patterns() -> crate::Result {
        let all = ["a", "b", "a"];
        assert_eq!(feature_checks(&[], &all)?, ["a", "b"]);
        assert_eq!(feature_checks(&["b".into(), "c".into()], &all)?, ["b"]);
        for value in ["", "*", "--workspace", "a b"] {
            assert!(feature_checks(&[value.into()], &all).is_err());
            assert!(feature_checks(&[], &[value]).is_err());
        }
        Ok(())
    }
}
