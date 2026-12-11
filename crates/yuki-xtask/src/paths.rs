//! 工作区路径与项目本地 `.toolchain/` 子进程环境解析。

use std::env;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::Result;

/// 折叠路径中的 `.` 与 `..` 片段而不访问文件系统。
pub fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match normalized.components().next_back() {
                Some(Component::Normal(_)) => {
                    normalized.pop();
                }
                _ if !normalized.has_root() => normalized.push(component.as_os_str()),
                _ => {}
            },
            component => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

/// 工作区根路径与本地工具缓存目录上下文。
#[derive(Debug, Clone)]
pub struct Project {
    root: PathBuf,
    cache: PathBuf,
    force_local_toolchain: bool,
}

impl Project {
    /// 由 `xtask` 自身的 `CARGO_MANIFEST_DIR`（位于 `<root>/crates/xtask`）自动定位工作区根。
    ///
    /// 若已设置 `CARGO_HOME` / `RUSTUP_HOME` 则直接继承；未设置且本地存在 `.toolchain/` 子目录时自动补齐。
    ///
    /// # Errors
    /// `manifest_dir` 无法向上回溯两级目录，或工作区路径无法转换为绝对路径时返回错误。
    pub fn from_xtask_manifest(manifest_dir: impl AsRef<Path>) -> Result<Self> {
        let root = manifest_dir
            .as_ref()
            .ancestors()
            .nth(2)
            .ok_or("xtask must be located at crates/xtask under the workspace")?
            .to_path_buf();
        Self::from_root(root)
    }

    /// 由显式工作区根目录构造 [`Project`]，相对路径按调用时的当前目录解析。
    ///
    /// # Errors
    /// 根目录无法转换为绝对路径时返回 I/O 错误。
    pub fn from_root(root: PathBuf) -> Result<Self> {
        let root = std::path::absolute(root)?;
        let cache = root.join(".toolchain");
        Ok(Self {
            root,
            cache,
            force_local_toolchain: false,
        })
    }

    /// 要求外部调用方在启动 Cargo 前已将 `CARGO_HOME` 与 `RUSTUP_HOME` 设为仓库本地 `.toolchain/`。
    ///
    /// 适用于强制隔离本机全局缓存的产品仓库。
    ///
    /// # Errors
    /// 环境变量缺失或未指向仓库 `.toolchain/` 对应路径时返回错误。
    pub fn require_local_toolchain(mut self) -> Result<Self> {
        for (variable, subdir) in [("CARGO_HOME", "cargo"), ("RUSTUP_HOME", "rustup")] {
            let expected = self.cache.join(subdir);
            let configured = env::var_os(variable).map(PathBuf::from);
            if !configured.is_some_and(|value| same_absolute_path(&value, &expected)) {
                return Err(format!(
                    "Set {variable}={} before starting Cargo.",
                    expected.display()
                )
                .into());
            }
        }
        self.force_local_toolchain = true;
        Ok(self)
    }

    /// 返回工作区根目录。
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 返回仓库本地 `.toolchain/` 目录。
    pub fn cache(&self) -> &Path {
        &self.cache
    }

    /// 构造以工作区根目录为 cwd 的子进程 [`Command`]。
    pub fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut command = Command::new(program);
        command.current_dir(&self.root);
        if self.force_local_toolchain {
            command
                .env("CARGO_HOME", self.cache.join("cargo"))
                .env("RUSTUP_HOME", self.cache.join("rustup"));
        } else {
            if env::var_os("CARGO_HOME").is_none() && self.cache.join("cargo").is_dir() {
                command.env("CARGO_HOME", self.cache.join("cargo"));
            }
            if env::var_os("RUSTUP_HOME").is_none() && self.cache.join("rustup").is_dir() {
                command.env("RUSTUP_HOME", self.cache.join("rustup"));
            }
        }
        command
    }

    /// 构造运行于工作区根目录的 `cargo` 命令。
    pub fn cargo(&self) -> Command {
        self.command("cargo")
    }
}

fn same_absolute_path(configured: &Path, expected: &Path) -> bool {
    if !configured.is_absolute() {
        return false;
    }
    if configured == expected {
        return true;
    }
    matches!(
        (configured.canonicalize(), expected.canonicalize()),
        (Ok(configured), Ok(expected)) if configured == expected
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::normalize_path;

    #[cfg(not(miri))]
    #[test]
    fn relative_root_is_absolute_before_building_subcommands() -> super::Result {
        let project = super::Project::from_root("relative-workspace".into())?;
        let expected = std::env::current_dir()?.join("relative-workspace");

        assert_eq!(project.root(), expected);
        assert_eq!(project.cache(), expected.join(".toolchain"));
        assert_eq!(
            project.command("cargo").get_current_dir(),
            Some(expected.as_path())
        );
        Ok(())
    }

    #[test]
    fn normalize_path_collapses_dot_and_parent_components() {
        assert_eq!(
            normalize_path(Path::new(
                "/repo/crates/xtask/../yuki-platform/./Cargo.toml"
            )),
            Path::new("/repo/crates/yuki-platform/Cargo.toml")
        );
        assert_eq!(
            normalize_path(Path::new("../crates/./xtask")),
            Path::new("../crates/xtask")
        );
        assert_eq!(
            normalize_path(Path::new("../../src")),
            Path::new("../../src")
        );
        assert_eq!(
            normalize_path(Path::new("a/../../src")),
            Path::new("../src")
        );
    }
}
