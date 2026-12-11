//! 运行 Miri、依赖审计（`cargo-deny`）与行覆盖率基线统计（`cargo-llvm-cov`）。

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::metadata::WorkspaceMetadata;
use crate::paths::Project;
use crate::tools::{CARGO_DENY, LLVM_COV, NIGHTLY, install_lock};
use crate::{Result, command};

const TEST_SOURCES: &str = r"(^|[/\\])(tests[/\\]|tests?\.rs$)";

/// Miri 检查目标配置。
#[derive(Clone, Copy, Debug)]
pub struct MiriSpec<'a> {
    /// 执行 `--lib` 测试的库 crate 列表。
    pub lib_packages: &'a [&'a str],
    /// 执行 `--bin <name>` 测试的可执行 crate `(package, bin)` 列表。
    pub bin_targets: &'a [(&'a str, &'a str)],
}

/// 按 `deny.toml` 执行 `cargo-deny` 依赖审计（RustSec 公告、许可证与来源）。
///
/// # Errors
/// 工具安装失败或存在审计违规时返回错误。
pub fn dependency_audit(project: &Project, config_path: &str) -> Result {
    let tool = CARGO_DENY.install(project)?;
    command::run(project.command(tool).args([
        "--all-features",
        "--config",
        config_path,
        "check",
        "--hide-inclusion-graph",
    ]))
}

/// 配置使用仓库独立目标目录和 sysroot 的锁定 Miri 命令。
pub fn miri_command(project: &Project) -> std::process::Command {
    let mut cmd = project.command("cargo");
    cmd.env("RUSTUP_TOOLCHAIN", NIGHTLY)
        .arg("miri")
        .env("CARGO_TARGET_DIR", project.root().join("target/miri"))
        .env(
            "MIRI_SYSROOT",
            project.cache().join("miri-sysroot").join(NIGHTLY),
        )
        .env_remove("MIRIFLAGS")
        .env_remove("MIRI")
        .env_remove("MIRI_LIB_SRC")
        .env_remove("MIRI_NO_STD");
    cmd
}

/// 使用锁定的 nightly 工具链在独立 sysroot 上运行 Miri 单元测试。
///
/// # Errors
/// 工具链组件安装、sysroot 构建或任一 Miri 用例失败时返回错误。
pub fn miri(project: &Project, spec: &MiriSpec<'_>) -> Result {
    ensure_rustup_components(project, NIGHTLY, &["miri", "rust-src"])?;
    {
        let _lock = install_lock(project, "miri-sysroot")?;
        command::run(miri_command(project).arg("setup"))?;
    }

    if !spec.lib_packages.is_empty() {
        let mut lib_cmd = miri_command(project);
        lib_cmd.arg("test");
        for package in spec.lib_packages {
            lib_cmd.args(["-p", package]);
        }
        lib_cmd.args(["--lib", "--locked"]);
        command::run(&mut lib_cmd)?;
    }

    for &(package, bin) in spec.bin_targets {
        let mut bin_cmd = miri_command(project);
        bin_cmd.args(["test", "-p", package, "--bin", bin, "--locked"]);
        command::run(&mut bin_cmd)?;
    }
    Ok(())
}

/// 使用锁定的 nightly 工具链与 AddressSanitizer（`-Zsanitizer=address -Zbuild-std`）运行指定包测试。
///
/// 当前支持 `x86_64-unknown-linux-gnu` 与 `aarch64-apple-darwin` 宿主。
///
/// # Errors
/// 宿主不支持、组件安装失败或任一 sanitizer 测试失败时返回错误。
pub fn sanitize(project: &Project, packages: &[&str], locked: bool) -> Result {
    let output = command::output(
        project
            .command("rustc")
            .env_remove("RUSTUP_TOOLCHAIN")
            .arg("-vV"),
    )?;
    let version = String::from_utf8(output.stdout)?;
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .ok_or("rustc -vV 缺少 host 字段")?;
    if !matches!(host, "x86_64-unknown-linux-gnu" | "aarch64-apple-darwin") {
        return Err(format!("当前未接入 {host} 的 Rust AddressSanitizer").into());
    }

    ensure_rustup_components(project, NIGHTLY, &["rust-src"])?;
    let mut cmd = project.command("cargo");
    cmd.env("RUSTUP_TOOLCHAIN", NIGHTLY)
        .env("CARGO_TARGET_DIR", project.root().join("target/asan"))
        .env("CARGO_ENCODED_RUSTFLAGS", "-Zsanitizer=address")
        .env("CARGO_ENCODED_RUSTDOCFLAGS", "-Zsanitizer=address")
        .arg("test");
    if locked {
        cmd.arg("--locked");
    }
    for package in packages {
        cmd.args(["-p", package]);
    }
    cmd.args(["-Zbuild-std", "--target", host]);
    command::run(&mut cmd)
}

/// 运行 `cargo-llvm-cov` 生成全 workspace 覆盖率报告并输出与 `baseline_pct` 的差值。
///
/// # Errors
/// `llvm-tools` / `cargo-llvm-cov` 安装失败或报告解析失败时返回错误。
pub fn coverage(project: &Project, baseline_pct: f64) -> Result {
    let _lock = install_lock(project, "coverage")?;
    let toolchain = active_toolchain(project)?;
    ensure_rustup_components(project, &toolchain, &["llvm-tools"])?;
    let tool = LLVM_COV.install(project)?;

    let out_dir = project.root().join("target/rust-coverage");
    fs::create_dir_all(&out_dir)?;
    let report_path = out_dir.join("report.json");
    let summary_path = out_dir.join("summary.txt");

    let mut cmd = project.command(&tool);
    cmd.env("RUSTUP_TOOLCHAIN", &toolchain)
        .args([
            "llvm-cov",
            "--locked",
            "--workspace",
            "--all-features",
            "--json",
            "--ignore-filename-regex",
            TEST_SOURCES,
            "--output-path",
        ])
        .arg(&report_path);
    command::run(&mut cmd)?;

    let metadata = WorkspaceMetadata::load_no_deps_locked(project)?;
    let report: Value = serde_json::from_slice(&fs::read(&report_path)?)?;
    let summary = format_coverage_summary(&report, &metadata, baseline_pct)?;
    fs::write(&summary_path, &summary)?;
    print!("{summary}");
    Ok(())
}

fn active_toolchain(project: &Project) -> Result<String> {
    let output = command::output(
        project
            .command("rustup")
            .env_remove("RUSTUP_TOOLCHAIN")
            .args(["show", "active-toolchain"]),
    )?;
    String::from_utf8(output.stdout)?
        .split_whitespace()
        .next()
        .map(str::to_owned)
        .ok_or_else(|| "找不到当前工作区的 Rust 工具链".into())
}

fn ensure_rustup_components(project: &Project, toolchain: &str, components: &[&str]) -> Result {
    let installed = command::output(
        project
            .command("rustup")
            .env_remove("RUSTUP_TOOLCHAIN")
            .args(["component", "list", "--installed", "--toolchain", toolchain]),
    );
    if let Ok(output) = installed {
        let installed = String::from_utf8(output.stdout)?;
        let missing: Vec<_> = components
            .iter()
            .copied()
            .filter(|component| {
                !installed.lines().any(|line| {
                    let installed = line.trim().trim_end_matches(" (installed)");
                    installed == *component || installed.starts_with(&format!("{component}-"))
                })
            })
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        return install_rustup_components(project, toolchain, &missing);
    }
    install_rustup_components(project, toolchain, components)
}

fn install_rustup_components(project: &Project, toolchain: &str, components: &[&str]) -> Result {
    let mut cmd = project.command("rustup");
    cmd.env_remove("RUSTUP_TOOLCHAIN").args([
        "toolchain",
        "install",
        toolchain,
        "--profile",
        "minimal",
        "--no-self-update",
    ]);
    for component in components {
        cmd.args(["--component", component]);
    }
    command::run(&mut cmd)
}

/// 纯函数汇总 LLVM JSON 覆盖率报告中的按包与全仓行覆盖率。
///
/// # Errors
/// 报告缺少 `data[0].files` 字段时返回错误。
pub fn format_coverage_summary(
    report: &Value,
    metadata: &WorkspaceMetadata,
    baseline_pct: f64,
) -> std::result::Result<String, String> {
    let files = report["data"]
        .as_array()
        .and_then(|data| data.first())
        .and_then(|entry| entry["files"].as_array())
        .ok_or_else(|| "LLVM 覆盖率报告缺少 data[0].files".to_owned())?;

    let mut per_package: BTreeMap<&str, (u64, u64)> = metadata
        .packages
        .iter()
        .map(|pkg| (pkg.name.as_str(), (0, 0)))
        .collect();

    for file in files {
        let Some(filename) = file["filename"].as_str() else {
            continue;
        };
        let path = Path::new(filename);
        let Some(pkg) = metadata.package_for_path(path) else {
            continue;
        };
        let covered = file["summary"]["lines"]["covered"].as_u64().unwrap_or(0);
        let count = file["summary"]["lines"]["count"].as_u64().unwrap_or(0);
        if let Some(totals) = per_package.get_mut(pkg.name.as_str()) {
            totals.0 += covered;
            totals.1 += count;
        }
    }

    let mut total_covered = 0u64;
    let mut total_count = 0u64;
    let mut out = format!("Rust 行覆盖率基线报告（基准 {baseline_pct:.1}%）：\n");
    for (name, (covered, count)) in &per_package {
        total_covered += covered;
        total_count += count;
        let pct = percentage(*covered, *count);
        let delta = pct - baseline_pct;
        let _ = writeln!(
            out,
            "  {name:<20} {covered:>5}/{count:<5} ({pct:5.1}%, 差值 {delta:+5.1}%)"
        );
    }
    let total_pct = percentage(total_covered, total_count);
    let total_delta = total_pct - baseline_pct;
    let _ = writeln!(
        out,
        "  {:<20} {total_covered:>5}/{total_count:<5} ({total_pct:5.1}%, 差值 {total_delta:+5.1}%)",
        "TOTAL"
    );
    Ok(out)
}

fn percentage(covered: u64, count: u64) -> f64 {
    if count == 0 {
        100.0
    } else {
        (covered as f64 / count as f64) * 100.0
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use super::format_coverage_summary;
    use crate::metadata::{WorkspaceMetadata, WorkspacePackage};

    #[test]
    fn summarizes_per_crate_and_total_line_coverage() -> Result<(), String> {
        let metadata = WorkspaceMetadata {
            packages: vec![WorkspacePackage {
                id: "platform#0.1.0".to_owned(),
                name: "yuki-platform".to_owned(),
                source: None,
                manifest_path: PathBuf::from("/repo/crates/yuki-platform/Cargo.toml"),
                directory: PathBuf::from("/repo/crates/yuki-platform"),
                targets: Vec::new(),
                dependencies: Vec::new(),
            }],
        };
        let report = json!({
            "data": [{
                "files": [
                    {
                        "filename": "/repo/crates/yuki-platform/src/path.rs",
                        "summary": { "lines": { "covered": 90, "count": 100 } }
                    }
                ]
            }]
        });

        let summary = format_coverage_summary(&report, &metadata, 85.0)?;
        assert!(summary.contains("yuki-platform"), "{summary}");
        assert!(summary.contains("90.0%"), "{summary}");
        assert!(summary.contains("+5.0%"), "{summary}");
        Ok(())
    }

    #[test]
    fn nested_package_coverage_is_not_charged_to_outer_package() -> Result<(), String> {
        let metadata = WorkspaceMetadata {
            packages: vec![
                WorkspacePackage {
                    id: "outer#0.1.0".to_owned(),
                    name: "outer".to_owned(),
                    source: None,
                    manifest_path: PathBuf::from("/repo/crates/outer/Cargo.toml"),
                    directory: PathBuf::from("/repo/crates/outer"),
                    targets: Vec::new(),
                    dependencies: Vec::new(),
                },
                WorkspacePackage {
                    id: "child#0.1.0".to_owned(),
                    name: "child".to_owned(),
                    source: None,
                    manifest_path: PathBuf::from("/repo/crates/outer/child/Cargo.toml"),
                    directory: PathBuf::from("/repo/crates/outer/child"),
                    targets: Vec::new(),
                    dependencies: Vec::new(),
                },
            ],
        };
        let report = json!({
            "data": [{
                "files": [
                    {
                        "filename": "/repo/crates/outer/src/lib.rs",
                        "summary": { "lines": { "covered": 5, "count": 10 } }
                    },
                    {
                        "filename": "/repo/crates/outer/child/src/lib.rs",
                        "summary": { "lines": { "covered": 9, "count": 10 } }
                    }
                ]
            }]
        });

        let summary = format_coverage_summary(&report, &metadata, 85.0)?;
        let outer = summary
            .lines()
            .find(|line| line.contains("outer"))
            .ok_or("missing outer coverage row")?;
        let child = summary
            .lines()
            .find(|line| line.contains("child"))
            .ok_or("missing child coverage row")?;
        assert!(outer.contains("5/10"), "{summary}");
        assert!(!outer.contains("9/10"), "{summary}");
        assert!(child.contains("9/10"), "{summary}");
        Ok(())
    }
}
