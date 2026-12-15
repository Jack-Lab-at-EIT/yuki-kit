//! 用 Cargo 已检出的 Git 对象识别源码变更，沿解析后的反向依赖找到工作区入口。
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

/// 比较同一 Git 来源的两个完整锁定提交，返回首先消费受影响包的工作区成员。
///
/// 调用方须保证只替换了版本、各包的 Rust 输入位于各自 src 下，并只豁免不参与构建的路径。
/// 缺少 Git 历史、输入不明、依赖无法定位时返回 None，调用者须扩大检查范围。
pub fn git_dependency_consumers(
    metadata: &Value,
    url: &str,
    old: &str,
    new: &str,
    ignored: impl Fn(&str) -> bool,
) -> Option<BTreeSet<String>> {
    if old == new
        || [old, new]
            .iter()
            .any(|s| s.len() != 40 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return None;
    }
    let source = format!("git+{url}?rev={new}#{new}");
    let packages = metadata["packages"].as_array()?;
    let mut dirs = BTreeMap::new();
    let first = packages.iter().find(|p| p["source"] == source)?;
    let dir = Path::new(first["manifest_path"].as_str()?).parent()?;
    let root = git(dir, &["rev-parse", "--show-toplevel"])?;
    let checkout = Path::new(root.trim_end()).canonicalize().ok()?;
    for package in packages.iter().filter(|p| p["source"] == source) {
        let dir = Path::new(package["manifest_path"].as_str()?).parent()?;
        let relative = dir
            .canonicalize()
            .ok()?
            .strip_prefix(&checkout)
            .ok()?
            .to_str()?
            .replace(std::path::MAIN_SEPARATOR, "/");
        let prefix = if relative.is_empty() {
            "src/".to_owned()
        } else {
            format!("{relative}/src/")
        };
        if dirs.insert(prefix, package["id"].as_str()?).is_some() {
            return None;
        }
    }
    let changes = git(
        &checkout,
        &[
            "diff",
            "--no-ext-diff",
            "--ignore-submodules=none",
            "--no-renames",
            "--no-relative",
            "--name-only",
            "-z",
            old,
            new,
            "--",
        ],
    )?;
    let mut changed = BTreeSet::new();
    for path in changes.split_terminator('\0') {
        if ignored(path) {
            continue;
        }
        if !path.ends_with(".rs") {
            return None;
        }
        let mut owners = dirs
            .iter()
            .filter(|(prefix, _)| path.starts_with(prefix.as_str()));
        changed.insert(*owners.next()?.1);
        if owners.next().is_some() {
            return None;
        }
    }
    workspace_entries(metadata, changed)
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn workspace_entries<'a>(
    metadata: &'a Value,
    changed: BTreeSet<&'a str>,
) -> Option<BTreeSet<String>> {
    let mut members = BTreeMap::new();
    for id in metadata["workspace_members"].as_array()? {
        let package = metadata["packages"]
            .as_array()?
            .iter()
            .find(|p| p["id"] == *id)?;
        members.insert(id.as_str()?, package["name"].as_str()?);
    }
    let mut reverse = BTreeMap::<_, Vec<_>>::new();
    for node in metadata["resolve"]["nodes"].as_array()? {
        for dep in node["deps"].as_array()? {
            reverse
                .entry(dep["pkg"].as_str()?)
                .or_default()
                .push(node["id"].as_str()?);
        }
    }
    let mut result = BTreeSet::new();
    let mut pending = Vec::from_iter(changed);
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let Some(name) = members.get(id) {
            result.insert((*name).to_owned());
        } else {
            pending.extend(reverse.get(id)?);
        }
    }
    (!result.is_empty()).then_some(result)
}

#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn pins_follow_external_edges_and_reject_incomplete_evidence()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = yuki_platform::staging::Staging::create(&std::env::temp_dir(), "scope")?;
        let root = temp.path().canonicalize()?;
        let run = |args: &[&str]| {
            git(&root, args).ok_or_else(|| std::io::Error::other("fixture git failed"))
        };
        run(&["init", "--object-format=sha1"])?;
        run(&["config", "core.hooksPath", ".git/no-hooks"])?;
        let commit = |name: &str, content: &str| -> Result<String, Box<dyn std::error::Error>> {
            fs::write(root.join(name), content)?;
            run(&["add", "--", name])?;
            run(&[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--no-gpg-sign",
                "-m",
                "fixture",
            ])?;
            Ok(run(&["rev-parse", "HEAD"])?.trim().to_owned())
        };
        fs::create_dir_all(root.join("a/src"))?;
        let old = commit("a/src/lib.rs", "before")?;
        let new = commit("a/src/lib.rs", "after")?;
        let mixed = commit("build.rs", "shared")?;
        let select = |from: &str, to: &str, dir: &str| {
            let data = json!({"packages":[{"id":"a","source":format!("git+https://example.invalid/lib?rev={to}#{to}"),"manifest_path":root.join(dir).join("Cargo.toml")},{"id":"app","name":"client"},{"id":"cli","name":"cli"}],
                "workspace_members":["app","cli"],"resolve":{"nodes":[{"id":"a","deps":[]},{"id":"mid","deps":[{"pkg":"a"}]},{"id":"app","deps":[{"pkg":"mid"}]},{"id":"cli","deps":[{"pkg":"app"}]}]}});
            git_dependency_consumers(&data, "https://example.invalid/lib", from, to, |_| false)
        };
        assert_eq!(
            select(&old, &new, "a"),
            Some(BTreeSet::from(["client".into()]))
        );
        assert_eq!(select(&old, &mixed, "a"), None);
        run(&["replace", &mixed, &new])?;
        assert_eq!(select(&old, &mixed, "a"), None);
        assert_eq!(select(&"0".repeat(40), &new, "a"), None);
        assert_eq!(select(&old, &new, "other"), None);
        assert_eq!(select("HEAD", &new, "a"), None);
        Ok(())
    }
}
