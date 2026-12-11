//! 统一调用并解析 `cargo metadata`，供分层检查、覆盖率统计与测试范围规划复用。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::paths::{self, Project};
use crate::{Result, command};

/// 从 `cargo metadata --no-deps` 提取的 workspace 成员集合。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceMetadata {
    /// workspace 成员包列表。
    pub packages: Vec<WorkspacePackage>,
}

/// 单个 workspace 成员包的路径、目标源文件与直接依赖声明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspacePackage {
    /// Cargo 包唯一 ID。
    pub id: String,
    /// 包名。
    pub name: String,
    /// Cargo 来源；workspace path package 通常为 `None`，注册表 package 则包含 registry source。
    pub source: Option<String>,
    /// `Cargo.toml` 绝对路径。
    pub manifest_path: PathBuf,
    /// 包所在目录。
    pub directory: PathBuf,
    /// 该包所有 Cargo target（`lib`、`bin`、`test` 等）的 `src_path`。
    pub targets: Vec<PathBuf>,
    /// 直接依赖声明列表。
    pub dependencies: Vec<DeclaredDependency>,
}

/// `Cargo.toml` 中声明的单个直接依赖条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredDependency {
    /// 真实依赖包名。
    pub name: String,
    /// Cargo source for registry or git dependencies; `None` for local path dependencies.
    pub source: Option<String>,
    /// 若为路径依赖则记录其路径。
    pub path: Option<PathBuf>,
    /// 依赖类型（`None` 表示 normal，`Some("dev")` / `Some("build")`）。
    pub kind: Option<String>,
    /// 是否为可选依赖。
    pub optional: bool,
    /// 目标平台限定表达式。
    pub target: Option<String>,
    /// 重命名别名。
    pub rename: Option<String>,
}

impl WorkspaceMetadata {
    /// 返回拥有指定路径的最深 workspace package。
    ///
    /// Package 目录重叠时选择目录层级最深的成员。目标源文件仅在路径精确匹配时
    /// 可建立归属，以支持显式放在 package 目录外的 Cargo target。
    pub fn package_for_path(&self, path: &Path) -> Option<&WorkspacePackage> {
        let path = paths::normalize_path(path);
        let mut best: Option<(&WorkspacePackage, usize)> = None;

        for package in &self.packages {
            let directory = paths::normalize_path(&package.directory);
            let directory_depth = directory.components().count();
            let matches_directory = path.starts_with(&directory);
            let matches_target = has_target_path(package, &path);
            if !matches_directory && !matches_target {
                continue;
            }

            let depth = if matches_directory {
                directory_depth
            } else {
                0
            };
            if best.is_none_or(|(_, best_depth)| depth > best_depth) {
                best = Some((package, depth));
            }
        }

        best.map(|(package, _)| package)
    }

    /// 返回路径所属的最深成员，以及显式使用该文件的所有 Cargo target 所属成员。
    pub(crate) fn packages_affected_by_path(&self, path: &Path) -> Vec<&WorkspacePackage> {
        let path = paths::normalize_path(path);
        let owner = self.package_for_path(&path);
        owner
            .into_iter()
            .chain(self.packages.iter().filter(|package| {
                owner.is_none_or(|owner| owner.id != package.id) && has_target_path(package, &path)
            }))
            .collect()
    }

    /// 执行 `cargo metadata --no-deps --format-version 1` 并解析 workspace 成员。
    ///
    /// # Errors
    /// `cargo metadata` 执行失败或 JSON 结构不合法时返回错误。
    pub fn load_no_deps(project: &Project) -> Result<Self> {
        let mut cargo = project.cargo();
        Self::load_no_deps_with(&mut cargo, false)
    }

    /// 执行完整的 `cargo metadata --locked --all-features` 解析以校验锁文件，再解析成员。
    ///
    /// # Errors
    /// `Cargo.lock` 过期、命令执行失败或 JSON 结构不合法时返回错误。
    pub fn load_no_deps_locked(project: &Project) -> Result<Self> {
        let mut cargo = project.cargo();
        Self::load_no_deps_with(&mut cargo, true)
    }

    /// 使用调用方指定的 Cargo 命令加载并解析 `--no-deps` 元数据。
    ///
    /// # Errors
    /// `cargo metadata` 执行失败或 JSON 结构不合法时返回错误。
    pub fn load_no_deps_with(cargo: &mut Command, locked: bool) -> Result<Self> {
        let raw = if locked {
            load_raw_with(cargo, "--all-features", true)?
        } else {
            load_raw_with(cargo, "--no-deps", false)?
        };
        parse_workspace_metadata(&raw).map_err(Into::into)
    }

    /// 识别指定成员对其他 workspace 成员的路径依赖。
    pub fn workspace_dependencies<'a>(&'a self, package: &'a WorkspacePackage) -> Vec<&'a str> {
        let member_dirs: BTreeMap<&str, PathBuf> = self
            .packages
            .iter()
            .map(|member| {
                (
                    member.name.as_str(),
                    paths::normalize_path(&member.directory),
                )
            })
            .collect();
        let mut result = Vec::new();
        for dependency in &package.dependencies {
            let Some(member_dir) = member_dirs.get(dependency.name.as_str()) else {
                continue;
            };
            if dependency
                .path
                .as_deref()
                .is_some_and(|path| paths::normalize_path(path) == *member_dir)
            {
                result.push(dependency.name.as_str());
            }
        }
        result
    }

    /// 返回从给定包开始、沿真实 workspace 依赖边向所有消费者扩展的闭包。
    ///
    /// 仅将依赖路径与成员目录相符的声明视为 workspace 边；重名的 crates.io
    /// 依赖不会误入闭包。
    pub fn consumer_closure<'a>(
        &'a self,
        changed: impl IntoIterator<Item = &'a str>,
    ) -> BTreeSet<String> {
        let mut reverse: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for package in &self.packages {
            for dependency in &package.dependencies {
                let Some(path) = dependency.path.as_deref() else {
                    continue;
                };
                let target = self.packages.iter().find(|member| {
                    member.name == dependency.name
                        && paths::normalize_path(path) == paths::normalize_path(&member.directory)
                });
                if let Some(target) = target {
                    reverse
                        .entry(target.name.as_str())
                        .or_default()
                        .push(package.name.as_str());
                }
            }
        }

        let mut closure = BTreeSet::new();
        let mut pending: Vec<_> = changed.into_iter().collect();
        while let Some(package) = pending.pop() {
            if closure.insert(package.to_owned())
                && let Some(consumers) = reverse.get(package)
            {
                pending.extend(consumers.iter().copied());
            }
        }
        closure
    }

    /// 沿声明的本地依赖边与 Cargo 实际解析出的 workspace 边计算消费者闭包。
    ///
    /// Cargo package ID 用于识别由 `[patch]` 等机制解析为 workspace 成员的依赖，
    /// 即使依赖声明本身仍指向注册表来源。声明边保留所有 target/build/dev 条件，
    /// 使闭包对当前目标平台和 feature 组合保持保守。
    pub fn consumer_closure_with_resolved<'a>(
        &'a self,
        changed: impl IntoIterator<Item = &'a str>,
        resolved: &Value,
    ) -> std::result::Result<BTreeSet<String>, String> {
        let mut reverse: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for package in &self.packages {
            for dependency in &package.dependencies {
                let Some(path) = dependency.path.as_deref() else {
                    continue;
                };
                let target = self.packages.iter().find(|member| {
                    member.name == dependency.name
                        && paths::normalize_path(path) == paths::normalize_path(&member.directory)
                });
                if let Some(target) = target {
                    reverse.entry(&target.id).or_default().push(&package.id);
                }
            }
        }

        let members: BTreeMap<&str, &WorkspacePackage> = self
            .packages
            .iter()
            .map(|package| (package.id.as_str(), package))
            .collect();
        for node in required_array(&resolved["resolve"], "nodes")? {
            let source_id = required_string(node, "id")?;
            for edge in required_array(node, "deps")? {
                let target_id = required_string(edge, "pkg")?;
                reverse.entry(target_id).or_default().push(source_id);
            }
        }

        let mut closure_ids = BTreeSet::new();
        let mut pending: Vec<String> = changed
            .into_iter()
            .filter_map(|name| {
                self.packages
                    .iter()
                    .find(|package| package.name == name)
                    .map(|package| package.id.clone())
            })
            .collect();
        while let Some(package_id) = pending.pop() {
            if closure_ids.insert(package_id.clone())
                && let Some(consumers) = reverse.get(package_id.as_str())
            {
                pending.extend(consumers.iter().map(|consumer| (*consumer).to_owned()));
            }
        }
        Ok(closure_ids
            .iter()
            .filter_map(|id| members.get(id.as_str()).map(|package| package.name.clone()))
            .collect())
    }
}

fn has_target_path(package: &WorkspacePackage, path: &Path) -> bool {
    package
        .targets
        .iter()
        .any(|target| paths::normalize_path(target) == path)
}

/// 执行指定 scope（如 `--no-deps` 或 `--all-features`）的 `cargo metadata` 并返回原始 JSON。
///
/// # Errors
/// `cargo metadata` 执行失败或 JSON 解析失败时返回错误。
pub fn load_raw(project: &Project, scope: &str) -> Result<Value> {
    let mut cargo = project.cargo();
    load_raw_with(&mut cargo, scope, false)
}

/// 以 `--locked` 执行指定 scope 的 `cargo metadata` 并返回原始 JSON。
///
/// # Errors
/// `Cargo.lock` 过期、命令执行失败或 JSON 解析失败时返回错误。
pub fn load_raw_locked(project: &Project, scope: &str) -> Result<Value> {
    let mut cargo = project.cargo();
    load_raw_with(&mut cargo, scope, true)
}

/// 执行完整、锁定且启用所有 feature 的 Cargo 解析图。
///
/// `--no-deps` 无法验证锁文件是否完整，因此需要锁文件校验的入口应使用此函数。
pub fn load_resolved_locked(project: &Project) -> Result<Value> {
    load_raw_locked(project, "--all-features")
}

fn load_raw_with(cargo: &mut Command, scope: &str, locked: bool) -> Result<Value> {
    cargo.arg("metadata");
    if locked {
        cargo.arg("--locked");
    }
    let output = command::output(cargo.args([scope, "--format-version", "1"]))?;
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("无法读取 Cargo 元数据：{error}").into())
}

/// 纯函数解析 `cargo metadata --format-version 1` JSON 中的 workspace 成员。
///
/// # Errors
/// 必需字段缺失或类型不匹配时返回可读错误说明。
pub fn parse_workspace_metadata(
    metadata: &Value,
) -> std::result::Result<WorkspaceMetadata, String> {
    let mut member_ids = required_array(metadata, "workspace_members")?
        .iter()
        .map(|id| {
            id.as_str()
                .ok_or_else(|| "workspace member id 不是字符串".to_owned())
        })
        .collect::<std::result::Result<BTreeSet<_>, _>>()?;

    let mut packages = Vec::new();
    for package in required_array(metadata, "packages")? {
        let id = required_string(package, "id")?;
        if !member_ids.remove(id) {
            continue;
        }
        let name = required_string(package, "name")?;
        let source = package
            .get("source")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let manifest = required_string(package, "manifest_path")?;
        let directory = Path::new(manifest)
            .parent()
            .ok_or_else(|| format!("{name} 的 manifest 缺少父目录：{manifest}"))?
            .to_path_buf();
        let targets = parse_targets(package)?;
        let dependencies = parse_dependencies(package)?;

        packages.push(WorkspacePackage {
            id: id.to_owned(),
            name: name.to_owned(),
            source,
            manifest_path: PathBuf::from(manifest),
            directory,
            targets,
            dependencies,
        });
    }

    if let Some(missing) = member_ids.first() {
        return Err(format!("workspace member 在 packages 中缺失：{missing}"));
    }

    Ok(WorkspaceMetadata { packages })
}

fn parse_targets(package: &Value) -> std::result::Result<Vec<PathBuf>, String> {
    let Some(raw_targets) = package.get("targets") else {
        return Ok(Vec::new());
    };
    let targets = raw_targets
        .as_array()
        .ok_or_else(|| "metadata 字段 targets 不是数组".to_owned())?;
    targets
        .iter()
        .map(|target| required_string(target, "src_path").map(PathBuf::from))
        .collect()
}

fn parse_dependencies(package: &Value) -> std::result::Result<Vec<DeclaredDependency>, String> {
    let Some(raw_dependencies) = package.get("dependencies") else {
        return Ok(Vec::new());
    };
    let dependencies = raw_dependencies
        .as_array()
        .ok_or_else(|| "metadata 字段 dependencies 不是数组".to_owned())?;
    dependencies
        .iter()
        .map(|dependency| {
            let name = required_string(dependency, "name")?.to_owned();
            let source = dependency
                .get("source")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let path = dependency
                .get("path")
                .and_then(Value::as_str)
                .map(PathBuf::from);
            let kind = dependency
                .get("kind")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let optional = dependency
                .get("optional")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let target = dependency
                .get("target")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let rename = dependency
                .get("rename")
                .and_then(Value::as_str)
                .map(str::to_owned);
            Ok(DeclaredDependency {
                name,
                source,
                path,
                kind,
                optional,
                target,
                rename,
            })
        })
        .collect()
}

/// 读取 JSON 对象中的必需数组字段。
///
/// # Errors
/// 字段缺失或非数组时返回错误。
pub fn required_array<'a>(value: &'a Value, key: &str) -> std::result::Result<&'a [Value], String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("metadata 字段 {key} 缺失或不是数组"))
}

/// 读取 JSON 对象中的必需字符串字段。
///
/// # Errors
/// 字段缺失或非字符串时返回错误。
pub fn required_string<'a>(value: &'a Value, key: &str) -> std::result::Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("metadata 字段 {key} 缺失或不是字符串"))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use super::{WorkspaceMetadata, WorkspacePackage, parse_workspace_metadata};

    #[test]
    fn package_path_ownership_includes_exact_target_paths() {
        let metadata = WorkspaceMetadata {
            packages: vec![WorkspacePackage {
                id: "external-target#0.1.0".to_owned(),
                name: "external-target".to_owned(),
                source: None,
                manifest_path: PathBuf::from("/repo/crates/external-target/Cargo.toml"),
                directory: PathBuf::from("/repo/crates/external-target"),
                targets: vec![PathBuf::from("/repo/shared/bin.rs")],
                dependencies: Vec::new(),
            }],
        };

        assert_eq!(
            metadata
                .package_for_path(Path::new("/repo/shared/bin.rs"))
                .map(|package| package.name.as_str()),
            Some("external-target")
        );
    }

    #[test]
    fn parses_workspace_members_and_workspace_dependencies() -> Result<(), String> {
        let raw = json!({
            "workspace_members": [
                "path+file:///repo/crates/yuki-platform#yuki-platform@0.1.0",
                "path+file:///repo/crates/yuki-xtask#yuki-xtask@0.1.0"
            ],
            "packages": [
                {
                    "id": "path+file:///repo/crates/yuki-platform#yuki-platform@0.1.0",
                    "name": "yuki-platform",
                    "manifest_path": "/repo/crates/yuki-platform/Cargo.toml",
                    "dependencies": []
                },
                {
                    "id": "path+file:///repo/crates/yuki-xtask#yuki-xtask@0.1.0",
                    "name": "yuki-xtask",
                    "manifest_path": "/repo/crates/yuki-xtask/Cargo.toml",
                    "dependencies": [
                        {
                            "name": "yuki-platform",
                            "path": "/repo/crates/yuki-xtask/../yuki-platform",
                            "kind": null,
                            "optional": false,
                            "target": null,
                            "rename": null
                        }
                    ]
                }
            ]
        });

        let workspace = parse_workspace_metadata(&raw)?;
        assert_eq!(workspace.packages.len(), 2);
        assert_eq!(
            workspace.packages[0].directory,
            PathBuf::from("/repo/crates/yuki-platform")
        );
        assert_eq!(
            workspace.workspace_dependencies(&workspace.packages[1]),
            vec!["yuki-platform"]
        );
        Ok(())
    }

    #[test]
    fn rejects_missing_workspace_member() {
        let missing_member = json!({
            "workspace_members": ["missing#0.1.0"],
            "packages": []
        });
        let error = parse_workspace_metadata(&missing_member)
            .err()
            .unwrap_or_default();
        assert!(
            error.contains("workspace member 在 packages 中缺失"),
            "实际错误：{error}"
        );
    }

    #[test]
    fn consumer_closure_uses_member_paths_instead_of_names_alone() -> Result<(), String> {
        let raw = json!({
            "workspace_members": ["platform#0.1.0", "app#0.1.0"],
            "packages": [
                {
                    "id": "platform#0.1.0",
                    "name": "yuki-platform",
                    "source": null,
                    "manifest_path": "/repo/crates/yuki-platform/Cargo.toml",
                    "dependencies": []
                },
                {
                    "id": "app#0.1.0",
                    "name": "app",
                    "source": null,
                    "manifest_path": "/repo/crates/app/Cargo.toml",
                    "dependencies": [
                        {
                            "name": "yuki-platform",
                            "source": "registry+https://github.com/rust-lang/crates.io-index",
                            "path": null,
                            "kind": "dev",
                            "optional": true,
                            "target": "cfg(unix)",
                            "rename": null
                        }
                    ]
                }
            ]
        });

        let workspace = parse_workspace_metadata(&raw)?;
        assert_eq!(workspace.packages[0].source, None);
        assert_eq!(
            workspace.consumer_closure(["yuki-platform"]),
            ["yuki-platform".to_owned()].into_iter().collect()
        );
        Ok(())
    }

    #[test]
    fn resolved_package_ids_cover_patched_and_indirect_workspace_consumers() -> Result<(), String> {
        let raw = json!({
            "workspace_members": ["platform#0.1.0", "app#0.1.0"],
            "packages": [
                { "id": "platform#0.1.0", "name": "yuki-platform", "manifest_path": "/repo/platform/Cargo.toml", "dependencies": [] },
                { "id": "app#0.1.0", "name": "app", "manifest_path": "/repo/app/Cargo.toml", "dependencies": [
                    { "name": "yuki-platform", "source": "registry+https://github.com/rust-lang/crates.io-index", "path": null, "kind": null, "optional": false }
                ] }
            ]
        });
        let resolved = json!({ "resolve": { "nodes": [
            { "id": "platform#0.1.0", "deps": [], "features": [] },
            { "id": "app#0.1.0", "deps": [{ "pkg": "bridge#1.0.0", "name": "bridge", "dep_kinds": [{ "kind": null, "target": null }] }], "features": [] },
            { "id": "bridge#1.0.0", "deps": [{ "pkg": "platform#0.1.0", "name": "yuki-platform", "dep_kinds": [{ "kind": null, "target": null }] }], "features": [] }
        ] } });
        let workspace = parse_workspace_metadata(&raw)?;
        assert_eq!(
            workspace.consumer_closure_with_resolved(["yuki-platform"], &resolved)?,
            ["app".to_owned(), "yuki-platform".to_owned()]
                .into_iter()
                .collect()
        );
        Ok(())
    }
}
