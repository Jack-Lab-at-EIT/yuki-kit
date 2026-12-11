//! 编译并原子安装仓库本机 Rust Git hooks（`pre-commit`、`pre-push`）。

use std::env::consts::EXE_SUFFIX;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::{Result, command, paths::Project, tools};

const LEGACY_DIRECTORY: &str = ".githooks";
const SHARED_DIRECTORY: &str = "yuki-kit-hooks";

/// 编译指定 `xtask` 二进制目标并原子安装至 Git common directory 的共享 hooks 目录。
///
/// `locked = true` 时向 `cargo build` 透传 `--locked`。
///
/// # Errors
/// 已配置其他自定义 `core.hooksPath`、编译失败或文件安装失败时返回错误。
pub fn install(project: &Project, xtask_package: &str, hook_binary: &str, locked: bool) -> Result {
    let common_dir = common_git_dir(project)?;
    let _lock = tools::install_lock_in(&common_dir.join("yuki-kit-locks"), "git-hooks")?;
    let directory = common_dir.join(SHARED_DIRECTORY);
    let current = project
        .command("git")
        .args([
            "config",
            "--show-scope",
            "--type=path",
            "--get",
            "core.hooksPath",
        ])
        .output()?;
    let mut legacy_directories = Vec::new();
    match current.status.code() {
        Some(0) => {
            let output = std::str::from_utf8(&current.stdout)?.trim_end_matches(['\n', '\r']);
            let (scope, value) = output.split_once('\t').ok_or("Git 未返回 hooks 配置范围")?;
            let configured = Path::new(value);
            let absolute = if configured.is_absolute() {
                configured.to_path_buf()
            } else {
                project.root().join(configured)
            };
            let managed = configured.is_absolute() && same_path(&absolute, &directory);
            let legacy = configured == Path::new(LEGACY_DIRECTORY)
                || is_legacy_hooks_path(&absolute, &common_dir);
            if scope != "local" || (!managed && !legacy) {
                return Err(format!("已配置其他 Git hooksPath（{scope}：{value}）").into());
            }
            if legacy && !managed {
                legacy_directories = if configured.is_absolute() {
                    vec![absolute]
                } else {
                    relative_legacy_paths(project, configured)?
                };
            }
        }
        Some(1) if current.stderr.is_empty() => {}
        _ => {
            return Err(format!(
                "读取 Git hooksPath 失败：{}",
                String::from_utf8_lossy(&current.stderr)
            )
            .into());
        }
    }

    let executable = build_hook(project, xtask_package, hook_binary, locked)?;
    for directory in &legacy_directories {
        verify_legacy_hooks(directory, &executable)?;
    }
    let staging = tools::Staging::create(&directory, "hook")?;
    for hook in ["pre-commit", "pre-push"] {
        let name = format!("{hook}{EXE_SUFFIX}");
        let pending = staging.path().join(&name);
        fs::copy(&executable, &pending)?;
        fs::rename(pending, directory.join(name))?;
    }
    command::run(project.command("git").args([
        "config",
        "--local",
        "core.hooksPath",
        directory.to_str().ok_or("Git hooks 路径不是有效 UTF-8")?,
    ]))?;
    println!("已安装 Git hooks：pre-commit、pre-push");
    Ok(())
}

fn relative_legacy_paths(project: &Project, path: &Path) -> Result<Vec<PathBuf>> {
    let output =
        command::output(
            project
                .command("git")
                .args(["worktree", "list", "--porcelain", "-z"]),
        )?;
    let paths: Vec<_> = std::str::from_utf8(&output.stdout)?
        .split_terminator('\0')
        .filter_map(|entry| entry.strip_prefix("worktree "))
        .map(|root| Path::new(root).join(path))
        .collect();
    if paths.is_empty() {
        return Err("Git 未返回任何 worktree，无法核实旧 hooks".into());
    }
    Ok(paths)
}

fn verify_legacy_hooks(directory: &Path, generated: &Path) -> Result {
    let hooks = ["pre-commit", "pre-push"].map(|hook| format!("{hook}{EXE_SUFFIX}"));
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        if name != ".gitignore"
            && name != "hooks.rs"
            && !hooks.iter().any(|hook| name == hook.as_str())
        {
            return Err(format!(
                "无法迁移旧 Git hooks：目录包含未受管理的文件 {}，已保留原配置",
                entry.path().display()
            )
            .into());
        }
    }

    let generated_bytes = fs::read(generated)?;
    for hook in &hooks {
        let path = directory.join(hook);
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("无法迁移旧 Git hook {}：{error}", path.display()))?;
        if !metadata.file_type().is_file() || fs::read(&path)? != generated_bytes {
            return Err(format!(
                "无法迁移旧 Git hook {}：文件不是当前生成的原生 hook，已保留原文件",
                path.display()
            )
            .into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            if metadata.permissions().mode() & 0o111 == 0 {
                return Err(format!(
                    "无法迁移旧 Git hook {}：文件不可执行，已保留原配置",
                    path.display()
                )
                .into());
            }
        }
    }
    Ok(())
}

fn common_git_dir(project: &Project) -> Result<PathBuf> {
    let output = project
        .command("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "读取 Git common directory 失败：{}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let value = std::str::from_utf8(&output.stdout)?.trim_end_matches(['\n', '\r']);
    let path = Path::new(value);
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        project.root().join(path)
    };
    Ok(absolute)
}

fn same_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    matches!((left.canonicalize(), right.canonicalize()), (Ok(left), Ok(right)) if left == right)
}

fn is_legacy_hooks_path(configured: &Path, common_dir: &Path) -> bool {
    if configured == Path::new(LEGACY_DIRECTORY) {
        return true;
    }
    let Ok(configured) = configured.canonicalize() else {
        return false;
    };
    if configured.file_name() != Some(std::ffi::OsStr::new(LEGACY_DIRECTORY)) {
        return false;
    }
    let Some(old_root) = configured.parent() else {
        return false;
    };
    let Ok(old_top) = git_path_at(old_root, "--show-toplevel") else {
        return false;
    };
    let Ok(old_common) = git_path_at(old_root, "--git-common-dir") else {
        return false;
    };
    same_path(old_root, &old_top)
        && same_path(&old_common, common_dir)
        && ["pre-commit", "pre-push"].into_iter().all(|hook| {
            let name = format!("{hook}{EXE_SUFFIX}");
            configured.join(name).is_file()
        })
}

fn git_path_at(root: &Path, query: &str) -> Result<PathBuf> {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "--path-format=absolute", query])
        .current_dir(root)
        .output()?;
    if !output.status.success() {
        return Err("读取旧 Git hooks 所属仓库失败".into());
    }
    let value = std::str::from_utf8(&output.stdout)?.trim_end_matches(['\n', '\r']);
    let path = Path::new(value);
    Ok(if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    })
}

/// 仅编译 Git hook 可执行文件，供 `cargo quality` 与 CI 复核构建边界。
///
/// # Errors
/// 编译失败或 Cargo 未产出可执行文件路径时返回错误。
pub fn check_build(
    project: &Project,
    xtask_package: &str,
    hook_binary: &str,
    locked: bool,
) -> Result {
    build_hook(project, xtask_package, hook_binary, locked).map(|_| ())
}

fn build_hook(
    project: &Project,
    xtask_package: &str,
    hook_binary: &str,
    locked: bool,
) -> Result<PathBuf> {
    let mut cmd = project.cargo();
    cmd.arg("build");
    if locked {
        cmd.arg("--locked");
    }
    let output = command::output(cmd.args([
        "--package",
        xtask_package,
        "--bin",
        hook_binary,
        "--message-format=json-render-diagnostics",
    ]))?;
    for line in std::str::from_utf8(&output.stdout)?.lines() {
        let message: Value = serde_json::from_str(line)?;
        if message["reason"] == "compiler-artifact"
            && message["target"]["name"] == hook_binary
            && let Some(path) = message["executable"].as_str()
        {
            return Ok(PathBuf::from(path));
        }
    }
    Err("Cargo 未返回 Git hook 可执行文件".into())
}

#[cfg(all(test, not(miri)))]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use crate::paths::Project;
    use crate::tools::Staging;
    use crate::{Result, command};

    use super::{SHARED_DIRECTORY, common_git_dir, relative_legacy_paths};

    #[test]
    fn associated_worktrees_resolve_to_the_same_shared_hooks_location() -> Result {
        let fixture = Staging::create(&std::env::temp_dir(), "yuki-hooks-worktree-test")?;
        let main = fixture.path().join("main");
        let linked = fixture.path().join("linked");
        std::fs::create_dir_all(&main)?;
        git(&main, &["init", "--quiet"])?;
        git(&main, &["config", "user.name", "Hook Test"])?;
        git(&main, &["config", "user.email", "hooks@example.invalid"])?;
        std::fs::write(main.join("tracked"), "fixture\n")?;
        git(&main, &["add", "tracked"])?;
        git(&main, &["commit", "--quiet", "-m", "fixture"])?;
        git(
            &main,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "linked",
                linked.to_str().ok_or("fixture path is not UTF-8")?,
            ],
        )?;

        let main_project = Project::from_root(main)?;
        let linked_project = Project::from_root(linked)?;
        let shared = common_git_dir(&main_project)?;
        let linked_shared = common_git_dir(&linked_project)?;
        assert_eq!(
            shared.join(SHARED_DIRECTORY),
            linked_shared.join(SHARED_DIRECTORY)
        );
        let legacy_paths = relative_legacy_paths(&main_project, Path::new(".githooks"))?;
        assert_eq!(legacy_paths.len(), 2);
        for project in [&main_project, &linked_project] {
            assert!(legacy_paths.iter().any(|legacy| {
                super::same_path(legacy.parent().unwrap_or(legacy), project.root())
            }));
        }
        Ok(())
    }

    #[test]
    fn legacy_custom_hook_is_rejected_without_modification() -> Result {
        let fixture = Staging::create(&std::env::temp_dir(), "yuki-hooks-custom-test")?;
        let legacy = fixture.path().join(".githooks");
        std::fs::create_dir_all(&legacy)?;
        let custom = b"#!/bin/sh\necho custom hook\n";
        let pre_commit = legacy.join(format!("pre-commit{}", super::EXE_SUFFIX));
        let pre_push = legacy.join(format!("pre-push{}", super::EXE_SUFFIX));
        std::fs::write(&pre_commit, custom)?;
        std::fs::write(&pre_push, custom)?;
        let generated = std::env::current_exe()?;

        let error = super::verify_legacy_hooks(&legacy, &generated)
            .err()
            .ok_or("custom hooks must prevent migration")?;

        assert!(error.to_string().contains("不是当前生成的原生 hook"));
        assert_eq!(std::fs::read(pre_commit)?, custom);
        assert_eq!(std::fs::read(pre_push)?, custom);
        Ok(())
    }

    #[test]
    fn legacy_hooks_matching_generated_binary_are_accepted() -> Result {
        let fixture = Staging::create(&std::env::temp_dir(), "yuki-hooks-generated-test")?;
        let legacy = fixture.path().join(".githooks");
        std::fs::create_dir_all(&legacy)?;
        let generated = std::env::current_exe()?;
        for hook in ["pre-commit", "pre-push"] {
            std::fs::copy(
                &generated,
                legacy.join(format!("{hook}{}", super::EXE_SUFFIX)),
            )?;
        }

        super::verify_legacy_hooks(&legacy, &generated)?;

        let custom_hook = legacy.join("commit-msg");
        let custom = b"#!/bin/sh\nexit 42\n";
        std::fs::write(&custom_hook, custom)?;
        let error = super::verify_legacy_hooks(&legacy, &generated)
            .err()
            .ok_or("an additional custom hook must prevent migration")?;
        assert!(error.to_string().contains("commit-msg"));
        assert_eq!(std::fs::read(custom_hook)?, custom);
        Ok(())
    }

    fn git(root: &Path, args: &[&str]) -> Result {
        command::output(
            Command::new("git")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", root.join("empty-gitconfig"))
                .args(args)
                .current_dir(root),
        )?;
        Ok(())
    }
}
