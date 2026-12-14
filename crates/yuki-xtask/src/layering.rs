//! 数据驱动的 workspace 分层与外部依赖红线检查器。
//!
//! 下游仓库只需声明自身的 [`LayeringPolicy`]（成员等级、允许边、默认零依赖红线、
//! 禁止的引擎/产品依赖前缀），即可复用同一套基于 `cargo metadata` 的严格检查逻辑。

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::metadata::{
    self, DeclaredDependency, WorkspaceMetadata, required_array, required_string,
};
use crate::paths::{self, Project};

/// 单个 workspace 成员的分层声明。
#[derive(Clone, Copy, Debug)]
pub struct LayerSpec {
    /// Cargo 包名。
    pub package: &'static str,
    /// 层级编号（依赖必须严格指向更低等级）。
    pub rank: u8,
    /// 允许直接依赖的 workspace 成员列表。
    pub allowed: &'static [&'static str],
    /// 若为 `true`，则禁止声明任何**非可选**外部或工作区依赖（如 `yuki-platform` 默认零依赖红线）。
    pub zero_required_dependencies: bool,
}

/// 工作区分层检查策略。
#[derive(Clone, Copy, Debug)]
pub struct LayeringPolicy {
    /// 工作区全部成员的分层登记表；未登记的成员将直接报错。
    pub layers: &'static [LayerSpec],
    /// 仅允许 `rank > max_engine_free_rank`（或列入 `engine_adapters`）的成员依赖的引擎前缀。
    pub forbidden_engine_prefixes: &'static [&'static str],
    /// 不允许依赖上述引擎前缀的最大层级（含）。
    pub max_engine_free_rank: u8,
    /// 禁止被任何 `yuki-*` 或 `cae-*` crate 反向依赖的产品前缀（如 `historia-`、`echo-`）。
    pub forbidden_product_prefixes: &'static [&'static str],
}

struct Member<'a> {
    layer: &'a LayerSpec,
    directory: &'a Path,
    dependencies: &'a [DeclaredDependency],
}

/// 加载当前工作区的 Cargo 元数据并按 [`LayeringPolicy`] 执行分层与外部依赖检查。
///
/// # Errors
/// 存在未登记成员、同级/反向/未登记 workspace 边或违规外部依赖时返回详细诊断。
pub fn check(project: &Project, policy: &LayeringPolicy) -> crate::Result {
    let resolved = metadata::load_resolved_locked(project)?;
    let metadata = metadata::parse_workspace_metadata(&resolved)?;
    let validate = |error| format!("Cargo 分层检查失败：\n{error}");
    validate_metadata_with_resolved(metadata, &resolved, policy).map_err(validate)?;
    Ok(())
}

/// 纯函数校验已解析的 [`WorkspaceMetadata`]，便于单元测试与 Miri 验证。
///
/// # Errors
/// 校验失败时返回多行错误详情。
pub fn validate_metadata(
    metadata: WorkspaceMetadata,
    policy: &LayeringPolicy,
) -> Result<(), String> {
    let members = map_workspace_members(&metadata, policy.layers)?;
    validate_declared_edges(&members, policy)
}

/// 校验声明、解析图及每个 crate 自身的默认 feature 集合。
pub fn validate_metadata_with_resolved(
    metadata: impl std::borrow::Borrow<WorkspaceMetadata>,
    resolved: &Value,
    policy: &LayeringPolicy,
) -> Result<(), String> {
    let members = map_workspace_members(metadata.borrow(), policy.layers)?;
    validate_declared_edges(&members, policy)?;
    validate_resolved_edges(&members, resolved)?;
    validate_default_features(&members, resolved)
}

fn validate_default_features(
    members: &BTreeMap<String, Member<'_>>,
    resolved: &Value,
) -> Result<(), String> {
    let mut violations = Vec::new();
    for package in required_array(resolved, "packages")? {
        let id = required_string(package, "id")?;
        let Some(member) = members.get(id) else {
            continue;
        };
        if !member.layer.zero_required_dependencies {
            continue;
        }
        let enabled = default_enabled_dependencies(package)?;
        for dependency in member.dependencies {
            let alias = dependency.rename.as_deref().unwrap_or(&dependency.name);
            if dependency.optional && enabled.contains(alias) {
                violations.push(format!(
                    "禁止的默认 feature 依赖：{} -> {}（默认 feature 启用 optional 依赖）",
                    member.layer.package, dependency.name
                ));
            }
        }
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations.join("\n"))
    }
}

fn default_enabled_dependencies(
    package: &Value,
) -> Result<std::collections::BTreeSet<String>, String> {
    let features = package
        .get("features")
        .and_then(Value::as_object)
        .ok_or_else(|| "metadata 字段 features 缺失或不是对象".to_owned())?;
    let dependencies = required_array(package, "dependencies")?;
    let aliases: std::collections::BTreeSet<String> = dependencies
        .iter()
        .filter(|dependency| dependency.get("optional").and_then(Value::as_bool) == Some(true))
        .map(|dependency| {
            dependency
                .get("rename")
                .and_then(Value::as_str)
                .or_else(|| dependency.get("name").and_then(Value::as_str))
                .ok_or_else(|| "metadata dependency 缺少 name/rename".to_owned())
                .map(str::to_owned)
        })
        .collect::<Result<_, _>>()?;
    let mut pending: Vec<String> = features
        .get("default")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let mut seen_features = std::collections::BTreeSet::new();
    let mut enabled = std::collections::BTreeSet::new();
    while let Some(feature) = pending.pop() {
        if let Some(alias) = feature.strip_prefix("dep:") {
            if aliases.contains(alias) {
                enabled.insert(alias.to_owned());
            }
        } else if let Some((alias, _)) = feature.split_once('/') {
            let alias = alias.strip_suffix('?').unwrap_or(alias);
            if aliases.contains(alias) && !feature.starts_with(&format!("{alias}?/")) {
                enabled.insert(alias.to_owned());
            }
        } else if let Some(references) = features.get(&feature).and_then(Value::as_array) {
            if seen_features.insert(feature) {
                pending.extend(
                    references
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned),
                );
            }
        } else if aliases.contains(&feature) {
            enabled.insert(feature);
        }
    }
    Ok(enabled)
}

fn map_workspace_members<'a>(
    metadata: &'a WorkspaceMetadata,
    layers: &'a [LayerSpec],
) -> Result<BTreeMap<String, Member<'a>>, String> {
    let mut members = BTreeMap::new();
    for package in &metadata.packages {
        let layer = layers
            .iter()
            .find(|layer| layer.package == package.name)
            .ok_or_else(|| {
                format!(
                    "workspace crate 未登记分层：{}（{}）",
                    package.name,
                    package.manifest_path.display()
                )
            })?;
        members.insert(
            package.id.clone(),
            Member {
                layer,
                directory: &package.directory,
                dependencies: &package.dependencies,
            },
        );
    }
    Ok(members)
}

fn validate_declared_edges(
    members: &BTreeMap<String, Member<'_>>,
    policy: &LayeringPolicy,
) -> Result<(), String> {
    let mut violations = Vec::new();
    for source in members.values() {
        for dependency in source.dependencies {
            if let Some(violation) = direct_dependency_violation(source.layer, dependency, policy) {
                violations.push(violation);
                continue;
            }
            let Some(destination) = members
                .values()
                .find(|member| member.layer.package == dependency.name)
            else {
                continue;
            };
            let Some(path) = dependency.path.as_deref() else {
                continue;
            };
            if paths::normalize_path(path) == paths::normalize_path(destination.directory)
                && let Some(violation) = edge_violation(
                    source.layer,
                    destination.layer,
                    dependency.kind.as_deref(),
                    dependency.target.as_deref(),
                    Some(dependency),
                )
            {
                violations.push(violation);
            }
        }
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations.join("\n"))
    }
}

fn validate_resolved_edges(
    members: &BTreeMap<String, Member<'_>>,
    resolved: &Value,
) -> Result<(), String> {
    let mut violations = Vec::new();
    for node in required_array(&resolved["resolve"], "nodes")? {
        let id = required_string(node, "id")?;
        let Some(source) = members.get(id) else {
            continue;
        };
        for edge in required_array(node, "deps")? {
            let destination_id = required_string(edge, "pkg")?;
            let Some(destination) = members.get(destination_id) else {
                continue;
            };
            let alias = required_string(edge, "name")?;
            for kind in required_array(edge, "dep_kinds")? {
                let kind_name = kind["kind"].as_str();
                let target = kind["target"].as_str();
                let declaration = source.dependencies.iter().find(|declaration| {
                    declaration.name == destination.layer.package
                        && declaration.kind.as_deref() == kind_name
                        && declaration.target.as_deref() == target
                        && declaration
                            .rename
                            .as_deref()
                            .is_none_or(|name| name.replace('-', "_") == alias)
                });
                if let Some(violation) = edge_violation(
                    source.layer,
                    destination.layer,
                    kind_name,
                    target,
                    declaration,
                ) {
                    violations.push(violation);
                }
            }
        }
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations.join("\n"))
    }
}

fn direct_dependency_violation(
    source: &LayerSpec,
    dependency: &DeclaredDependency,
    policy: &LayeringPolicy,
) -> Option<String> {
    let destination = dependency.name.as_str();
    let is_forbidden_engine = policy.forbidden_engine_prefixes.iter().any(|prefix| {
        destination == *prefix
            || destination.starts_with(&format!("{prefix}_"))
            || destination.starts_with(&format!("{prefix}-"))
    });
    let is_forbidden_product = policy
        .forbidden_product_prefixes
        .iter()
        .any(|prefix| destination.starts_with(prefix));

    let reason = if source.zero_required_dependencies && !dependency.optional {
        "默认零依赖基础 crate 禁止声明非可选依赖"
    } else if (source.package.starts_with("yuki-") || source.package.starts_with("cae-"))
        && is_forbidden_product
    {
        "yuki-* 和 cae-* crate 禁止反向依赖产品或业务层 crate"
    } else if source.rank <= policy.max_engine_free_rank && is_forbidden_engine {
        "底层基础与核心 crate 禁止依赖渲染/UI/媒体引擎框架"
    } else {
        return None;
    };
    let description = dependency_description(
        dependency.kind.as_deref(),
        dependency.target.as_deref(),
        Some(dependency),
    );
    Some(format!(
        "禁止的直接依赖：{} (L{}) -> {destination}（{description}）：{reason}",
        source.package, source.rank,
    ))
}

fn edge_violation(
    source: &LayerSpec,
    destination: &LayerSpec,
    kind: Option<&str>,
    target: Option<&str>,
    declaration: Option<&DeclaredDependency>,
) -> Option<String> {
    let reason = if source.rank <= destination.rank {
        "依赖必须指向严格更低的等级"
    } else if !source.allowed.contains(&destination.package) {
        "依赖边未登记"
    } else {
        return None;
    };
    let description = dependency_description(kind, target, declaration);
    Some(format!(
        "禁止的 workspace 依赖边：{} (L{}) -> {} (L{})（{description}）：{reason}",
        source.package, source.rank, destination.package, destination.rank,
    ))
}

fn dependency_description(
    kind: Option<&str>,
    target: Option<&str>,
    declaration: Option<&DeclaredDependency>,
) -> String {
    let mut description = kind.unwrap_or("normal").to_owned();
    if declaration.is_some_and(|value| value.optional) {
        description.push_str(", optional");
    }
    if let Some(target) = target {
        description.push_str(", target = ");
        description.push_str(target);
    }
    if let Some(alias) = declaration.and_then(|value| value.rename.as_deref()) {
        description.push_str(", rename = ");
        description.push_str(alias);
    }
    description
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{LayerSpec, LayeringPolicy, validate_metadata, validate_metadata_with_resolved};
    use crate::metadata::parse_workspace_metadata;

    const SAMPLE_POLICY: LayeringPolicy = LayeringPolicy {
        layers: &[
            LayerSpec {
                package: "yuki-platform",
                rank: 1,
                allowed: &[],
                zero_required_dependencies: true,
            },
            LayerSpec {
                package: "yuki-foundation",
                rank: 1,
                allowed: &[],
                zero_required_dependencies: false,
            },
            LayerSpec {
                package: "yuki-xtask",
                rank: 2,
                allowed: &["yuki-platform"],
                zero_required_dependencies: false,
            },
        ],
        forbidden_engine_prefixes: &["bevy", "slint", "wgpu", "ffmpeg-next"],
        max_engine_free_rank: 3,
        forbidden_product_prefixes: &["historia-", "echo-"],
    };

    fn check_raw(raw: &serde_json::Value) -> Result<(), String> {
        let metadata = parse_workspace_metadata(raw)?;
        validate_metadata(metadata, &SAMPLE_POLICY)
    }

    #[test]
    fn accepts_valid_graph_and_optional_platform_features() {
        let raw = json!({
            "workspace_members": ["platform#0.1.0", "foundation#0.1.0", "xtask#0.1.0"],
            "packages": [
                {
                    "id": "platform#0.1.0",
                    "name": "yuki-platform",
                    "manifest_path": "/repo/crates/yuki-platform/Cargo.toml",
                    "dependencies": [
                        { "name": "libc", "path": null, "kind": null, "optional": true }
                    ]
                },
                {
                    "id": "foundation#0.1.0",
                    "name": "yuki-foundation",
                    "manifest_path": "/repo/crates/yuki-foundation/Cargo.toml",
                    "dependencies": [
                        { "name": "glam", "path": null, "kind": null, "optional": false }
                    ]
                },
                {
                    "id": "xtask#0.1.0",
                    "name": "yuki-xtask",
                    "manifest_path": "/repo/crates/yuki-xtask/Cargo.toml",
                    "dependencies": [
                        { "name": "yuki-platform", "path": "/repo/crates/yuki-platform", "kind": null, "optional": false },
                        { "name": "serde_json", "path": null, "kind": null, "optional": false }
                    ]
                }
            ]
        });
        assert_eq!(check_raw(&raw), Ok(()));
    }

    #[test]
    fn cae_libraries_reject_optional_product_dependencies() -> Result<(), String> {
        let raw = json!({
            "workspace_members":["mesh"],
            "packages":[{"id":"mesh","name":"cae-mesh","manifest_path":"/repo/cae-mesh/Cargo.toml",
            "dependencies":[{"name":"echo-core","path":null,"kind":"build","optional":true}]}]
        });
        let policy = LayeringPolicy {
            layers: &[LayerSpec {
                package: "cae-mesh",
                rank: 1,
                allowed: &[],
                zero_required_dependencies: true,
            }],
            ..SAMPLE_POLICY
        };
        let error = validate_metadata(parse_workspace_metadata(&raw)?, &policy)
            .err()
            .ok_or("应拒绝产品依赖")?;
        assert!(
            error.contains("echo-core") && error.contains("反向依赖"),
            "{error}"
        );
        Ok(())
    }

    #[test]
    fn rejects_required_dependency_in_zero_dep_platform() {
        let raw = json!({
            "workspace_members": ["platform#0.1.0"],
            "packages": [
                {
                    "id": "platform#0.1.0",
                    "name": "yuki-platform",
                    "manifest_path": "/repo/crates/yuki-platform/Cargo.toml",
                    "dependencies": [
                        { "name": "serde", "path": null, "kind": null, "optional": false }
                    ]
                }
            ]
        });
        let error = check_raw(&raw).err().unwrap_or_default();
        assert!(error.contains("默认零依赖基础 crate"), "实际错误：{error}");
    }

    #[test]
    fn rejects_engine_or_product_dependency_and_same_rank_edge() {
        let raw = json!({
            "workspace_members": ["platform#0.1.0", "foundation#0.1.0"],
            "packages": [
                {
                    "id": "platform#0.1.0",
                    "name": "yuki-platform",
                    "manifest_path": "/repo/crates/yuki-platform/Cargo.toml",
                    "dependencies": []
                },
                {
                    "id": "foundation#0.1.0",
                    "name": "yuki-foundation",
                    "manifest_path": "/repo/crates/yuki-foundation/Cargo.toml",
                    "dependencies": [
                        { "name": "bevy_math", "path": null, "kind": null, "optional": false },
                        { "name": "historia-core", "path": null, "kind": null, "optional": false },
                        { "name": "yuki-platform", "path": "/repo/crates/yuki-platform", "kind": null, "optional": false }
                    ]
                }
            ]
        });
        let error = check_raw(&raw).err().unwrap_or_default();
        assert!(error.contains("bevy_math"), "实际错误：{error}");
        assert!(error.contains("historia-core"), "实际错误：{error}");
        assert!(error.contains("严格更低的等级"), "实际错误：{error}");
    }

    #[test]
    fn default_zero_dependency_rule_uses_package_default_features_only() -> Result<(), String> {
        let package = json!({
            "id": "platform#0.1.0",
            "name": "yuki-platform",
            "manifest_path": "/repo/crates/yuki-platform/Cargo.toml",
            "features": { "default": [], "libc": [], "crash-reporting": ["dep:libc"] },
            "dependencies": [
                { "name": "libc", "path": null, "kind": null, "optional": true, "rename": null }
            ]
        });
        let workspace = json!({
            "workspace_members": ["platform#0.1.0"],
            "packages": [package.clone()]
        });
        let all_features_graph = json!({ "packages": [package], "resolve": { "nodes": [
            { "id": "platform#0.1.0", "deps": [{ "pkg": "libc#0.2.0", "name": "libc", "dep_kinds": [{ "kind": null, "target": null }] }], "features": ["crash-reporting"] },
            { "id": "libc#0.2.0", "deps": [], "features": [] }
        ] } });
        let parsed = parse_workspace_metadata(&workspace)?;
        assert_eq!(
            validate_metadata_with_resolved(parsed, &all_features_graph, &SAMPLE_POLICY),
            Ok(())
        );

        let mut alias_feature = workspace.clone();
        alias_feature["packages"][0]["features"]["default"] = json!(["libc"]);
        let parsed = parse_workspace_metadata(&alias_feature)?;
        let mut alias_graph = all_features_graph.clone();
        alias_graph["packages"][0]["features"]["default"] = json!(["libc"]);
        assert_eq!(
            validate_metadata_with_resolved(parsed, &alias_graph, &SAMPLE_POLICY),
            Ok(())
        );

        let mut default_enabled = workspace;
        default_enabled["packages"][0]["features"]["default"] = json!(["crash-reporting"]);
        let parsed = parse_workspace_metadata(&default_enabled)?;
        let mut default_graph = all_features_graph;
        default_graph["packages"][0]["features"]["default"] = json!(["crash-reporting"]);
        let error = validate_metadata_with_resolved(parsed, &default_graph, &SAMPLE_POLICY)
            .err()
            .unwrap_or_default();
        assert!(
            error.contains("默认 feature 启用 optional 依赖"),
            "实际错误：{error}"
        );
        Ok(())
    }
}
