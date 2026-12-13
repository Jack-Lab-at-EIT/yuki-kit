//! 按变更路径与 Cargo 反向依赖闭包计算最小测试与验证范围。

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::layering::LayeringPolicy;
use crate::metadata::{self, WorkspaceMetadata};
use crate::paths::{self, Project};
use crate::{Result, command, hooks, layering, run_clippy, run_format};

/// 占位路径：Git 路径不是有效 UTF-8 时，增量选择器必须回退全范围。
pub const NON_UTF8_PATH: &str = "<non-utf8-git-path>";

/// 根据变更路径集合计算出的增量验证计划。
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct ChangePlan {
    /// 是否回退全工作区范围。
    pub full_scope: bool,
    /// 是否仅包含 Markdown / `LICENSE` 纯文档变更。
    pub docs_only: bool,
    /// 是否需要复核 Git hook 编译。
    pub hooks: bool,
    /// 直接受影响的工作区包。全量回退时为空。
    pub packages_l1: BTreeSet<String>,
    /// 排除 L1 的传递消费者。全量回退时包含所有工作区包。
    pub packages_l2: BTreeSet<String>,
    /// L1 和 L2 的并集。
    pub packages: BTreeSet<String>,
}

impl ChangePlan {
    fn full(metadata: &WorkspaceMetadata) -> Self {
        let packages: BTreeSet<_> = metadata
            .packages
            .iter()
            .map(|pkg| pkg.name.clone())
            .collect();
        Self {
            full_scope: true,
            packages_l2: packages.clone(),
            packages,
            ..Self::default()
        }
    }

    /// 按 GitHub Actions 的 `GITHUB_OUTPUT` 格式写出计划，包集合均为单行 JSON 数组。
    ///
    /// # Errors
    /// 写入失败时返回错误，输出流可能已包含部分字段。
    pub fn write_github_outputs(&self, mut output: impl Write) -> Result {
        writeln!(output, "full_scope={}", self.full_scope)?;
        writeln!(output, "docs_only={}", self.docs_only)?;
        writeln!(output, "hooks={}", self.hooks)?;
        writeln!(output, "packages={}", json_array(&self.packages))?;
        writeln!(output, "packages_l1={}", json_array(&self.packages_l1))?;
        writeln!(output, "packages_l2={}", json_array(&self.packages_l2))?;
        Ok(())
    }

    /// 将计划序列化为紧凑 JSON 对象。
    ///
    /// # Errors
    /// JSON 序列化失败时返回错误。
    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string(self)?)
    }
}

/// 将有序字符串集合编码成可直接用于 Actions 矩阵的单行 JSON 数组。
#[must_use]
pub fn json_array(values: &BTreeSet<String>) -> String {
    serde_json::Value::Array(
        values
            .iter()
            .cloned()
            .map(serde_json::Value::String)
            .collect(),
    )
    .to_string()
}

/// 按成员路径匹配工作区声明的依赖，建立从包名到直接消费者的映射。
#[must_use]
pub fn reverse_dependency_map(metadata: &WorkspaceMetadata) -> BTreeMap<String, BTreeSet<String>> {
    let mut reverse = BTreeMap::<String, BTreeSet<String>>::new();
    for package in &metadata.packages {
        for dependency in metadata.workspace_dependencies(package) {
            reverse
                .entry(dependency.to_owned())
                .or_default()
                .insert(package.name.clone());
        }
    }
    reverse
}

/// 从直接包出发，沿反向依赖图求传递消费者，环中的直接包仍只进入 L1。
#[must_use]
pub fn split_l1_l2(
    direct: &BTreeSet<String>,
    reverse_deps: &BTreeMap<String, BTreeSet<String>>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut pending: Vec<_> = direct.iter().collect();
    let mut downstream = BTreeSet::new();
    while let Some(package) = pending.pop() {
        if let Some(consumers) = reverse_deps.get(package) {
            for consumer in consumers {
                if !direct.contains(consumer) && downstream.insert(consumer.clone()) {
                    pending.push(consumer);
                }
            }
        }
    }
    (direct.clone(), downstream)
}

/// 使用锁定的 Cargo 解析图，按仓库相对路径写出变更数量与 GitHub Actions 计划。
/// 强制全量或无变更路径时，所有工作区包进入 L2。
///
/// # Errors
/// 加载或解析元数据失败、输出流写入失败时返回错误。
pub fn write_ci_plan(
    project: &Project,
    changed_paths: &[String],
    force_full: bool,
    mut output: impl Write,
) -> Result<ChangePlan> {
    let resolved = metadata::load_resolved_locked(project)?;
    let workspace = metadata::parse_workspace_metadata(&resolved)?;
    let plan = if force_full || changed_paths.is_empty() {
        ChangePlan::full(&workspace)
    } else {
        plan_for_paths_with_resolved(changed_paths, &workspace, project.root(), &resolved)?
    };
    writeln!(output, "changed_files={}", changed_paths.len())?;
    plan.write_github_outputs(&mut output)?;
    Ok(plan)
}

/// 打印当前工作树（或相对 `base`）的增量验证计划。
///
/// # Errors
/// Git 命令失败或 `cargo metadata` 加载失败时返回错误。非 UTF-8 Git 路径会以
/// [`NON_UTF8_PATH`] 表示，并使计划回退到全范围。
pub fn print_plan(project: &Project, base: Option<&str>) -> Result {
    let changed = collect_changed_paths(project, base)?;
    let resolved = metadata::load_resolved_locked(project)?;
    let workspace = metadata::parse_workspace_metadata(&resolved)?;
    let plan = plan_for_paths_with_resolved(&changed, &workspace, project.root(), &resolved)?;
    println!(
        "changed_files={}\nfull_scope={}\ndocs_only={}\nhooks={}\npackages={}",
        changed.len(),
        plan.full_scope,
        plan.docs_only,
        plan.hooks,
        plan.packages.iter().cloned().collect::<Vec<_>>().join(",")
    );
    Ok(())
}

/// 对当前工作树变更依次执行增量格式、分层检查、受影响包 Clippy / 测试与 Git hook 构建检查。
///
/// # Errors
/// 任一检查失败时返回错误。
pub fn verify_changed(
    project: &Project,
    base: Option<&str>,
    policy: &LayeringPolicy,
    xtask_package: &str,
    hook_binary: &str,
) -> Result {
    let changed = collect_changed_paths(project, base)?;
    if changed.is_empty() {
        println!("当前工作树相对基线无变更，跳过增量验证。");
        return Ok(());
    }
    let resolved = metadata::load_resolved_locked(project)?;
    let workspace = metadata::parse_workspace_metadata(&resolved)?;
    let plan = plan_for_paths_with_resolved(&changed, &workspace, project.root(), &resolved)?;
    if plan.docs_only {
        println!("仅检测到 Markdown / LICENSE 文档变更，跳过 Rust 编译与测试。");
        return Ok(());
    }

    run_format(project, true)?;
    layering::validate_metadata_with_resolved(workspace, &resolved, policy)
        .map_err(|error| format!("Cargo 分层检查失败：\n{error}"))?;

    let selected: Vec<String> = if plan.full_scope {
        Vec::new()
    } else {
        plan.packages.iter().cloned().collect()
    };

    if plan.full_scope || !selected.is_empty() {
        run_clippy(project, &selected, true)?;
        let mut test = project.cargo();
        test.args(["test", "--locked", "--all-features"]);
        if plan.full_scope {
            test.arg("--workspace");
        } else {
            for pkg in &selected {
                test.args(["-p", pkg]);
            }
        }
        command::run(&mut test)?;
    }
    if plan.full_scope || plan.hooks {
        hooks::check_build(project, xtask_package, hook_binary, true)?;
    }
    Ok(())
}

/// 收集相对基线的工作树、暂存区和未跟踪路径。
///
/// # Errors
/// 基线无效或 Git 命令失败时返回错误。非 UTF-8 路径会以 [`NON_UTF8_PATH`]
/// 表示，供调用方保守选择全范围。
pub fn collect_changed_paths(project: &Project, base: Option<&str>) -> Result<Vec<String>> {
    let reference = format!("{}^{{tree}}", base.unwrap_or("HEAD"));
    let output = command::output(project.command("git").args([
        "rev-parse",
        "--verify",
        "--end-of-options",
        &reference,
    ]))?;
    let tree = std::str::from_utf8(&output.stdout)?.trim_end();
    let mut paths = BTreeSet::new();
    for arguments in [
        &["diff", "--name-only", "--no-renames", "-z", tree, "--"][..],
        &[
            "diff",
            "--cached",
            "--name-only",
            "--no-renames",
            "-z",
            tree,
            "--",
        ][..],
        &["ls-files", "--others", "--exclude-standard", "-z"][..],
    ] {
        let output = command::output(project.command("git").args(arguments))?;
        paths.extend(parse_git_paths(&output.stdout).map(str::to_owned));
    }
    Ok(paths.into_iter().collect())
}

/// 解析 Git `-z` 输出中的 NUL 分隔路径。
///
/// 有效 UTF-8 路径会原样返回；无效条目返回 [`NON_UTF8_PATH`]，以便增量选择器
/// 将无法可靠分类的变更扩大到全范围。
pub fn parse_git_paths(output: &[u8]) -> impl Iterator<Item = &str> + '_ {
    output
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| std::str::from_utf8(path).unwrap_or(NON_UTF8_PATH))
}

/// 纯函数：由变更相对路径与 workspace 元数据计算反向依赖闭包。
pub fn plan_for_paths(
    changed_paths: &[String],
    metadata: &WorkspaceMetadata,
    root: &Path,
) -> ChangePlan {
    let mut plan = classify_paths(changed_paths, metadata, root);
    if !plan.full_scope {
        (plan.packages_l1, plan.packages_l2) =
            split_l1_l2(&plan.packages_l1, &reverse_dependency_map(metadata));
        plan.packages = plan.packages_l1.union(&plan.packages_l2).cloned().collect();
    }
    plan
}

/// 根据工作区声明规划范围，强制全量或路径为空时把所有包交给 L2。
pub fn plan_for_paths_with_fallback(
    changed_paths: &[String],
    metadata: &WorkspaceMetadata,
    root: &Path,
    force_full: bool,
) -> ChangePlan {
    if force_full || changed_paths.is_empty() {
        ChangePlan::full(metadata)
    } else {
        plan_for_paths(changed_paths, metadata, root)
    }
}

/// 与 [`plan_for_paths`] 相同，但也沿 Cargo 实际解析出的 package ID 图扩展闭包。
pub fn plan_for_paths_with_resolved(
    changed_paths: &[String],
    metadata: &WorkspaceMetadata,
    root: &Path,
    resolved: &serde_json::Value,
) -> std::result::Result<ChangePlan, String> {
    let mut plan = classify_paths(changed_paths, metadata, root);
    if !plan.full_scope {
        plan.packages = metadata.consumer_closure_with_resolved(
            plan.packages_l1.iter().map(String::as_str),
            resolved,
        )?;
        plan.packages_l2 = plan
            .packages
            .difference(&plan.packages_l1)
            .cloned()
            .collect();
    }
    Ok(plan)
}

fn classify_paths(
    changed_paths: &[String],
    metadata: &WorkspaceMetadata,
    root: &Path,
) -> ChangePlan {
    let mut plan = ChangePlan {
        docs_only: !changed_paths.is_empty(),
        ..ChangePlan::default()
    };

    let mut direct_packages = BTreeSet::new();

    // 先把索引路径规范化为 PathBuf，之后直接沿变更路径祖先查找。
    let root = paths::normalize_path(root);
    let member_directories: BTreeMap<PathBuf, &str> = metadata
        .packages
        .iter()
        .map(|package| {
            let directory = paths::normalize_path(&package.directory);
            (directory, package.name.as_str())
        })
        .collect();

    let mut target_owners = BTreeMap::<PathBuf, BTreeSet<&str>>::new();
    for package in &metadata.packages {
        for target in &package.targets {
            let target = paths::normalize_path(target);
            target_owners
                .entry(target)
                .or_default()
                .insert(package.name.as_str());
        }
    }

    for raw in changed_paths {
        if raw == NON_UTF8_PATH {
            plan.docs_only = false;
            plan.full_scope = true;
            continue;
        }
        // Git 路径使用 `/`；Windows 下兼容反斜杠输入，Unix 下将反斜杠保留为文件名字符。
        let relative_path = Path::new(raw);
        let changed_path = paths::normalize_path(&root.join(relative_path));
        if raw.ends_with(".md") || raw == "LICENSE" {
            continue;
        }
        plan.docs_only = false;

        if let Some(owners) = target_owners.get(&changed_path) {
            direct_packages.extend(owners.iter().copied());
        }

        if relative_path.starts_with(".githooks") {
            plan.hooks = true;
            continue;
        }
        let is_global_input = [
            Path::new("Cargo.toml"),
            Path::new("Cargo.lock"),
            Path::new("rust-toolchain.toml"),
            Path::new("deny.toml"),
            Path::new(".cargo/config.toml"),
        ]
        .contains(&relative_path)
            || relative_path.starts_with(".github");
        if is_global_input {
            plan.full_scope = true;
            continue;
        }

        let mut owned = target_owners.contains_key(&changed_path);
        for ancestor in changed_path.ancestors() {
            if let Some(package) = member_directories.get(ancestor) {
                direct_packages.insert(*package);
                owned = true;
                break;
            }
        }
        if !owned {
            // 无法归属到成员目录或显式 target 的文件，按全工作区保守验证。
            plan.full_scope = true;
        }
    }

    plan.hooks |= direct_packages
        .iter()
        .any(|package| *package == "xtask" || *package == "yuki-xtask");

    if plan.full_scope {
        return ChangePlan {
            hooks: plan.hooks,
            ..ChangePlan::full(metadata)
        };
    }
    plan.packages_l1 = direct_packages.into_iter().map(str::to_owned).collect();
    plan
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{NON_UTF8_PATH, parse_git_paths, plan_for_paths};
    use crate::metadata::{DeclaredDependency, WorkspaceMetadata, WorkspacePackage};

    fn sample_metadata() -> WorkspaceMetadata {
        WorkspaceMetadata {
            packages: vec![
                WorkspacePackage {
                    id: "platform#0.1.0".to_owned(),
                    name: "yuki-platform".to_owned(),
                    source: None,
                    manifest_path: PathBuf::from("/repo/crates/yuki-platform/Cargo.toml"),
                    directory: PathBuf::from("/repo/crates/yuki-platform"),
                    targets: Vec::new(),
                    dependencies: Vec::new(),
                },
                WorkspacePackage {
                    id: "yuki-xtask#0.1.0".to_owned(),
                    name: "yuki-xtask".to_owned(),
                    source: None,
                    manifest_path: PathBuf::from("/repo/crates/yuki-xtask/Cargo.toml"),
                    directory: PathBuf::from("/repo/crates/yuki-xtask"),
                    targets: Vec::new(),
                    dependencies: vec![DeclaredDependency {
                        name: "yuki-platform".to_owned(),
                        source: None,
                        path: Some(PathBuf::from("/repo/crates/yuki-platform")),
                        kind: None,
                        optional: false,
                        target: None,
                        rename: None,
                    }],
                },
                WorkspacePackage {
                    id: "foundation#0.1.0".to_owned(),
                    name: "yuki-foundation".to_owned(),
                    source: None,
                    manifest_path: PathBuf::from("/repo/crates/yuki-foundation/Cargo.toml"),
                    directory: PathBuf::from("/repo/crates/yuki-foundation"),
                    targets: Vec::new(),
                    dependencies: Vec::new(),
                },
            ],
        }
    }

    #[test]
    fn docs_only_change_skips_rust_tests() {
        let plan = plan_for_paths(
            &["README.md".to_owned(), "ai-docs/task-index.md".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );
        assert!(plan.docs_only);
        assert!(!plan.full_scope);
        assert!(plan.packages.is_empty());
    }

    #[test]
    fn platform_change_expands_to_reverse_dependent_yuki_xtask() {
        let plan = plan_for_paths(
            &["crates/yuki-platform/src/path.rs".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );
        assert!(!plan.docs_only);
        assert!(!plan.full_scope);
        assert!(plan.packages.contains("yuki-platform"));
        assert!(plan.packages.contains("yuki-xtask"));
        assert!(!plan.packages.contains("yuki-foundation"));
    }

    #[test]
    fn root_manifest_change_triggers_full_scope() {
        let plan = plan_for_paths(
            &["Cargo.toml".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );
        assert!(plan.full_scope);
        assert_eq!(plan.packages.len(), 3);
    }

    #[test]
    fn nested_package_change_selects_child_and_consumer() {
        let mut metadata = WorkspaceMetadata {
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
                WorkspacePackage {
                    id: "consumer#0.1.0".to_owned(),
                    name: "consumer".to_owned(),
                    source: None,
                    manifest_path: PathBuf::from("/repo/crates/consumer/Cargo.toml"),
                    directory: PathBuf::from("/repo/crates/consumer"),
                    targets: Vec::new(),
                    dependencies: vec![DeclaredDependency {
                        name: "child".to_owned(),
                        source: None,
                        path: Some(PathBuf::from("/repo/crates/outer/child")),
                        kind: None,
                        optional: false,
                        target: None,
                        rename: None,
                    }],
                },
            ],
        };

        let plan = plan_for_paths(
            &["crates/outer/child/src/lib.rs".to_owned()],
            &metadata,
            Path::new("/repo"),
        );

        assert!(!plan.full_scope);
        assert!(plan.packages.contains("child"));
        assert!(plan.packages.contains("consumer"));
        assert!(!plan.packages.contains("outer"));

        metadata.packages[0]
            .targets
            .push(PathBuf::from("/repo/crates/outer/child/src/lib.rs"));
        let plan = plan_for_paths(
            &["crates/outer/child/src/lib.rs".to_owned()],
            &metadata,
            Path::new("/repo"),
        );
        assert_eq!(plan.packages.len(), 3);
        assert!(plan.packages.contains("outer"));
        assert!(plan.packages.contains("child"));
        assert!(plan.packages.contains("consumer"));
    }

    #[test]
    fn external_target_selects_its_package_and_reverse_dependents() {
        let mut metadata = sample_metadata();
        metadata.packages[0]
            .targets
            .push(PathBuf::from("/repo/tools/platform-entry.rs"));

        let plan = plan_for_paths(
            &["tools/platform-entry.rs".to_owned()],
            &metadata,
            Path::new("/repo"),
        );

        assert!(!plan.full_scope);
        assert!(plan.packages.contains("yuki-platform"));
        assert!(plan.packages.contains("yuki-xtask"));
        assert!(!plan.packages.contains("yuki-foundation"));
    }

    #[test]
    fn shared_external_target_selects_every_owner_and_their_consumers() {
        let mut metadata = sample_metadata();
        for index in [0, 2] {
            metadata.packages[index]
                .targets
                .push(PathBuf::from("/repo/tools/shared-entry.rs"));
        }

        let plan = plan_for_paths(
            &["tools/shared-entry.rs".to_owned()],
            &metadata,
            Path::new("/repo"),
        );

        assert!(!plan.full_scope);
        assert_eq!(plan.packages.len(), 3);
        assert!(!plan.hooks);
    }

    #[test]
    fn shared_target_selects_hooks_when_xtask_is_not_directory_owner() {
        let mut metadata = sample_metadata();
        let target = PathBuf::from("/repo/crates/yuki-platform/shared-entry.rs");
        metadata.packages[0].targets.push(target.clone());
        metadata.packages[1].targets.push(target);

        let plan = plan_for_paths(
            &["crates/yuki-platform/shared-entry.rs".to_owned()],
            &metadata,
            Path::new("/repo"),
        );

        assert!(!plan.full_scope);
        assert!(plan.hooks);
        assert!(plan.packages.contains("yuki-platform"));
        assert!(plan.packages.contains("yuki-xtask"));
        assert!(!plan.packages.contains("yuki-foundation"));
    }

    #[test]
    fn unknown_path_keeps_the_conservative_full_scope_fallback() {
        let plan = plan_for_paths(
            &["scripts/custom-build-input".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );

        assert!(plan.full_scope);
        assert_eq!(plan.packages.len(), 3);
    }

    #[test]
    fn git_z_paths_preserve_utf8_and_mark_invalid_entries() {
        let paths: Vec<_> =
            parse_git_paths(b"crates/yuki-platform/src/lib.rs\0bad-\xff-path\0").collect();

        assert_eq!(paths, ["crates/yuki-platform/src/lib.rs", NON_UTF8_PATH]);
    }

    #[test]
    fn non_utf8_git_path_forces_full_scope() {
        let plan = plan_for_paths(
            &[NON_UTF8_PATH.to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );

        assert!(plan.full_scope);
        assert!(!plan.docs_only);
        assert_eq!(plan.packages.len(), 3);
    }

    #[cfg(unix)]
    #[test]
    fn literal_backslash_in_git_path_does_not_match_package_directory() {
        let plan = plan_for_paths(
            &[r"crates/yuki-platform\src\path.rs".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );

        assert!(plan.full_scope);
        assert_eq!(plan.packages.len(), 3);
    }

    #[test]
    fn empty_local_plan_and_conservative_ci_fallback() {
        let metadata = sample_metadata();
        let root = Path::new("/repo");
        let empty = plan_for_paths(&[], &metadata, root);
        assert_eq!(empty, super::ChangePlan::default());
        for (paths, force) in [
            (vec![], false),
            (vec!["README.md".to_owned()], true),
            (
                vec![
                    "Cargo.toml".to_owned(),
                    "crates/yuki-platform/src/lib.rs".to_owned(),
                ],
                false,
            ),
        ] {
            let full = super::plan_for_paths_with_fallback(&paths, &metadata, root, force);
            assert!(full.full_scope && !full.docs_only);
            assert!(full.packages_l1.is_empty());
            assert_eq!(full.packages_l2.len(), 3);
            assert_eq!(full.packages_l2, full.packages);
        }
    }

    #[test]
    fn transitive_consumers_exclude_direct_packages_even_in_cycles() {
        let mut metadata = sample_metadata();
        let mut dependency = metadata.packages[1].dependencies[0].clone();
        dependency.name.clone_from(&metadata.packages[1].name);
        dependency.path = Some(metadata.packages[1].directory.clone());
        metadata.packages[2].dependencies.push(dependency.clone());
        dependency.name.clone_from(&metadata.packages[2].name);
        dependency.path = Some(metadata.packages[2].directory.clone());
        metadata.packages[0].dependencies.push(dependency);
        let paths = [
            "crates/yuki-platform/src/lib.rs",
            "crates/yuki-xtask/src/xtask.rs",
        ]
        .map(str::to_owned);
        let single = plan_for_paths(&paths[..1], &metadata, Path::new("/repo"));
        assert_eq!(single.packages_l1, ["yuki-platform".to_owned()].into());
        assert_eq!(
            single.packages_l2,
            ["yuki-xtask", "yuki-foundation"].map(str::to_owned).into()
        );
        let both = plan_for_paths(&paths, &metadata, Path::new("/repo"));
        assert_eq!(
            both.packages_l1,
            ["yuki-platform", "yuki-xtask"].map(str::to_owned).into()
        );
        assert_eq!(both.packages_l2, ["yuki-foundation".to_owned()].into());
        assert_eq!(both.packages, single.packages);
        assert_eq!(both.packages.len(), 3);
    }

    #[test]
    fn resolved_indirect_consumer_joins_only_l2() -> crate::Result {
        let resolved = serde_json::json!({"resolve": {"nodes": [
            {"id": "external", "deps": [{"pkg": "yuki-xtask#0.1.0"}]},
            {"id": "foundation#0.1.0", "deps": [{"pkg": "external"}]}
        ]}});
        let plan = super::plan_for_paths_with_resolved(
            &["crates/yuki-platform/src/lib.rs".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
            &resolved,
        )?;
        assert_eq!(plan.packages_l1, ["yuki-platform".to_owned()].into());
        assert_eq!(
            plan.packages_l2,
            ["yuki-xtask", "yuki-foundation"].map(str::to_owned).into()
        );
        Ok(())
    }

    #[test]
    fn output_fields_match_json_and_preserve_escaping() -> crate::Result {
        let plan = plan_for_paths(
            &["crates/yuki-platform/src/lib.rs".to_owned()],
            &sample_metadata(),
            Path::new("/repo"),
        );
        let mut output = Vec::new();
        plan.write_github_outputs(&mut output)?;
        assert_eq!(
            String::from_utf8(output)?,
            concat!(
                "full_scope=false\ndocs_only=false\nhooks=false\n",
                "packages=[\"yuki-platform\",\"yuki-xtask\"]\n",
                "packages_l1=[\"yuki-platform\"]\npackages_l2=[\"yuki-xtask\"]\n"
            )
        );
        let json: serde_json::Value = serde_json::from_str(&plan.to_json()?)?;
        assert_eq!(
            json,
            serde_json::json!({
                "full_scope": false, "docs_only": false, "hooks": false,
                "packages": ["yuki-platform", "yuki-xtask"],
                "packages_l1": ["yuki-platform"], "packages_l2": ["yuki-xtask"]
            })
        );
        assert_eq!(
            super::json_array(&["a\n\"".to_owned()].into()),
            r#"["a\n\""]"#
        );
        assert!(plan.write_github_outputs(&mut [0_u8; 4][..]).is_err());
        Ok(())
    }

    // 加载真实 Cargo 解析图需要启动子进程，纯规划和序列化仍在 Miri 下运行。
    #[cfg(not(miri))]
    #[test]
    fn ci_plan_uses_locked_workspace_graph() -> crate::Result {
        let project = super::Project::from_xtask_manifest(env!("CARGO_MANIFEST_DIR"))?;
        let mut output = Vec::new();
        let plan = super::write_ci_plan(
            &project,
            &["crates/yuki-platform/src/lib.rs".to_owned()],
            false,
            &mut output,
        )?;
        assert!(output.starts_with(b"changed_files=1\n"));
        assert_eq!(plan.packages_l1, ["yuki-platform".to_owned()].into());
        assert!(plan.packages_l2.contains("yuki-xtask"));
        assert!(plan.packages_l2.contains("xtask"));
        Ok(())
    }
}
