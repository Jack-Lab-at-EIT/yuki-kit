//! 运行 Miri、依赖审计（`cargo-deny`）与行覆盖率基线统计（`cargo-llvm-cov`）。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::metadata::{self, WorkspaceMetadata};
use crate::paths::{self, Project};
use crate::tools::{CARGO_DENY, LLVM_COV, NIGHTLY, install_lock};
use crate::{Result, command};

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
            "--output-path",
        ])
        .arg(&report_path);
    command::run(&mut cmd)?;

    let raw_metadata = metadata::load_raw_locked(project, "--all-features")?;
    let mut metadata = metadata::parse_workspace_metadata(&raw_metadata)?;
    let excluded = retain_coverage_targets(&mut metadata, &raw_metadata)?;
    let report: Value = serde_json::from_slice(&fs::read(&report_path)?)?;
    let summary = summarize(&report, &metadata, baseline_pct, Some(&excluded))?;
    fs::write(&summary_path, &summary)?;
    print!("{summary}");
    Ok(())
}

fn retain_coverage_targets(
    metadata: &mut WorkspaceMetadata,
    raw: &Value,
) -> Result<BTreeSet<PathBuf>> {
    let mut excluded = BTreeSet::new();
    for package in metadata::required_array(raw, "packages")? {
        let id = metadata::required_string(package, "id")?;
        let Some(member) = metadata.packages.iter_mut().find(|member| member.id == id) else {
            continue;
        };
        member.targets.clear();
        for target in metadata::required_array(package, "targets")? {
            let source = PathBuf::from(metadata::required_string(target, "src_path")?);
            let kinds = metadata::required_array(target, "kind")?;
            if kinds.iter().any(|kind| {
                matches!(
                    kind.as_str(),
                    Some("test" | "custom-build" | "bench" | "example")
                )
            }) {
                excluded.insert(paths::normalize_path(&source));
            } else {
                member.targets.push(source);
            }
        }
    }
    Ok(excluded)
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
/// 报告缺少必需字段、计数无效或累加溢出时返回错误。
pub fn format_coverage_summary(
    report: &Value,
    metadata: &WorkspaceMetadata,
    baseline_pct: f64,
) -> std::result::Result<String, String> {
    summarize(report, metadata, baseline_pct, None)
}

fn summarize(
    report: &Value,
    metadata: &WorkspaceMetadata,
    baseline_pct: f64,
    excluded: Option<&BTreeSet<PathBuf>>,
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

    // 其他成员也可能把当前成员测试目录里的文件声明为生产入口。
    let production_targets: BTreeSet<_> = metadata
        .packages
        .iter()
        .flat_map(|package| &package.targets)
        .map(|target| paths::normalize_path(target))
        .collect();
    for file in files {
        let filename = file["filename"]
            .as_str()
            .ok_or_else(|| "LLVM 覆盖率报告的 file 缺少 filename 字符串".to_owned())?;
        let path = paths::normalize_path(Path::new(filename));
        // 覆盖率只记一次。成员目录内归最深包，目录外目标按
        // workspace metadata 顺序选择第一个声明该源文件的成员。
        let Some(owner) = metadata.package_for_path(&path) else {
            continue;
        };
        let relative = path
            .strip_prefix(paths::normalize_path(&owner.directory))
            .unwrap_or_else(|_| Path::new(path.file_name().unwrap_or_default()));
        if !production_targets.contains(&path)
            && (is_test_source(relative)
                || relative == Path::new("build.rs")
                || excluded.is_some_and(|files| files.contains(&path)))
        {
            continue;
        }
        let name = owner.name.as_str();
        let lines = file
            .get("summary")
            .and_then(|summary| summary.get("lines"))
            .ok_or_else(|| format!("LLVM 覆盖率文件缺少 summary.lines：{filename}"))?;
        let covered = lines["covered"]
            .as_u64()
            .ok_or_else(|| format!("LLVM 覆盖率文件缺少有效的 lines.covered：{filename}"))?;
        let count = lines["count"]
            .as_u64()
            .ok_or_else(|| format!("LLVM 覆盖率文件缺少有效的 lines.count：{filename}"))?;
        if covered > count {
            return Err(format!(
                "{filename} 的已覆盖行数 {covered} 超出总行数 {count}"
            ));
        }
        let totals = per_package.entry(name).or_default();
        totals.0 = totals.0.checked_add(covered).ok_or("包覆盖行数溢出")?;
        totals.1 = totals.1.checked_add(count).ok_or("包总行数溢出")?;
    }

    let mut total_covered = 0u64;
    let mut total_count = 0u64;
    let mut out = format!("Rust 行覆盖率基线报告（含内联测试，基准 {baseline_pct:.1}%）：\n");
    for (name, (covered, count)) in &per_package {
        total_covered = total_covered
            .checked_add(*covered)
            .ok_or("工作区覆盖行数溢出")?;
        total_count = total_count.checked_add(*count).ok_or("工作区总行数溢出")?;
        write_coverage_row(&mut out, name, *covered, *count, baseline_pct);
    }
    write_coverage_row(&mut out, "TOTAL", total_covered, total_count, baseline_pct);
    Ok(out)
}

fn is_test_source(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str() == "tests")
        || matches!(
            path.file_name().and_then(|name| name.to_str()),
            Some("test.rs" | "tests.rs")
        )
}

fn write_coverage_row(out: &mut String, name: &str, covered: u64, count: u64, baseline_pct: f64) {
    if count == 0 {
        let _ = writeln!(out, "  {name:<20} {covered:>5}/{count:<5} (无可执行行)");
    } else {
        let pct = covered as f64 / count as f64 * 100.0;
        let delta = pct - baseline_pct;
        let _ = writeln!(
            out,
            "  {name:<20} {covered:>5}/{count:<5} ({pct:5.1}%, 差值 {delta:+5.1}%)"
        );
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

    #[test]
    fn shared_target_uses_deepest_directory_then_first_external_owner() -> Result<(), String> {
        let metadata = WorkspaceMetadata {
            packages: vec![
                WorkspacePackage {
                    id: "outer#0.1.0".into(),
                    name: "outer".into(),
                    source: None,
                    manifest_path: "/repo/crates/outer/Cargo.toml".into(),
                    directory: "/repo/crates/outer".into(),
                    targets: vec![
                        "/repo/crates/outer/child/tests/shared.rs".into(),
                        "/repo/shared/entry.rs".into(),
                    ],
                    dependencies: Vec::new(),
                },
                WorkspacePackage {
                    id: "child#0.1.0".into(),
                    name: "child".into(),
                    source: None,
                    manifest_path: "/repo/crates/outer/child/Cargo.toml".into(),
                    directory: "/repo/crates/outer/child".into(),
                    targets: vec!["/repo/shared/entry.rs".into()],
                    dependencies: Vec::new(),
                },
            ],
        };
        let report = json!({"data": [{"files": [
            {"filename": "/repo/crates/outer/child/tests/shared.rs", "summary": {"lines": {"covered": 3, "count": 4}}},
            {"filename": "/repo/shared/entry.rs", "summary": {"lines": {"covered": 7, "count": 8}}}
        ]}]});

        let summary = format_coverage_summary(&report, &metadata, 85.0)?;
        let outer = summary
            .lines()
            .find(|line| line.starts_with("  outer "))
            .ok_or("missing outer row")?;
        let child = summary
            .lines()
            .find(|line| line.starts_with("  child "))
            .ok_or("missing child row")?;
        assert!(outer.contains("7/8"), "{summary}");
        assert!(child.contains("3/4"), "{summary}");
        Ok(())
    }

    #[test]
    fn rejects_package_count_overflow() -> Result<(), String> {
        let metadata = WorkspaceMetadata {
            packages: vec![WorkspacePackage {
                id: "demo#0.1.0".into(),
                name: "demo".into(),
                source: None,
                manifest_path: "/repo/demo/Cargo.toml".into(),
                directory: "/repo/demo".into(),
                targets: Vec::new(),
                dependencies: Vec::new(),
            }],
        };
        let report = json!({"data": [{"files": [
            {"filename": "/repo/demo/a.rs", "summary": {"lines": {"covered": 0, "count": u64::MAX}}},
            {"filename": "/repo/demo/b.rs", "summary": {"lines": {"covered": 0, "count": 1}}}
        ]}]});
        let error = match format_coverage_summary(&report, &metadata, 85.0) {
            Ok(_) => return Err("package line total must reject overflow".into()),
            Err(error) => error,
        };
        assert!(error.contains("包总行数溢出"), "{error}");
        Ok(())
    }

    #[test]
    fn rejects_workspace_count_overflow_across_packages() -> Result<(), String> {
        let metadata = WorkspaceMetadata {
            packages: vec![
                WorkspacePackage {
                    id: "first#0.1.0".into(),
                    name: "first".into(),
                    source: None,
                    manifest_path: "/repo/first/Cargo.toml".into(),
                    directory: "/repo/first".into(),
                    targets: Vec::new(),
                    dependencies: Vec::new(),
                },
                WorkspacePackage {
                    id: "second#0.1.0".into(),
                    name: "second".into(),
                    source: None,
                    manifest_path: "/repo/second/Cargo.toml".into(),
                    directory: "/repo/second".into(),
                    targets: Vec::new(),
                    dependencies: Vec::new(),
                },
            ],
        };
        let report = json!({"data": [{"files": [
            {"filename": "/repo/first/a.rs", "summary": {"lines": {"covered": 0, "count": u64::MAX}}},
            {"filename": "/repo/second/b.rs", "summary": {"lines": {"covered": 0, "count": 1}}}
        ]}]});
        let error = match format_coverage_summary(&report, &metadata, 85.0) {
            Ok(_) => return Err("workspace line total must reject overflow".into()),
            Err(error) => error,
        };
        assert!(error.contains("工作区总行数溢出"), "{error}");
        Ok(())
    }

    #[test]
    fn reports_packages_without_executable_lines() -> Result<(), String> {
        let metadata = WorkspaceMetadata {
            packages: vec![WorkspacePackage {
                id: "demo#0.1.0".into(),
                name: "demo".into(),
                source: None,
                manifest_path: "/repo/demo/Cargo.toml".into(),
                directory: "/repo/demo".into(),
                targets: Vec::new(),
                dependencies: Vec::new(),
            }],
        };
        let report = json!({"data": [{"files": [
            {"filename": "/repo/demo/src/lib.rs", "summary": {"lines": {"covered": 0, "count": 0}}}
        ]}]});
        let summary = format_coverage_summary(&report, &metadata, 85.0)?;
        assert!(summary.contains("0/0"), "{summary}");
        assert!(summary.contains("无可执行行"), "{summary}");
        assert!(
            !summary.contains("NaN") && !summary.contains("100.0%"),
            "{summary}"
        );
        Ok(())
    }
}
