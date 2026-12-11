//! LLVM 22.1.7 官方预编译工具链资产。

use std::fs;
use std::path::{Path, PathBuf};

use crate::{Result, paths::Project};

use super::{Archive, ArchiveKind, Target, install_profile};

/// 固定的 LLVM 工具链版本。
pub const VERSION: &str = "22.1.7";

const MACOS_ARM64: &[Archive<'static>] = &[Archive {
    url: "https://github.com/llvm/llvm-project/releases/download/llvmorg-22.1.7/LLVM-22.1.7-macOS-ARM64.tar.xz",
    sha256: "4177245188b0a30a6539c96b361dea56f253485756bfd8927a6a59e7301e7806",
    destination: "",
    kind: ArchiveKind::Tar,
}];

const LINUX_X64: &[Archive<'static>] = &[Archive {
    url: "https://github.com/llvm/llvm-project/releases/download/llvmorg-22.1.7/LLVM-22.1.7-Linux-X64.tar.xz",
    sha256: "edb0522b41e261819c06ea437d249f9b8acfa413d3805bc9920eec6fb76ff830",
    destination: "",
    kind: ArchiveKind::Tar,
}];

const WINDOWS_X64: &[Archive<'static>] = &[Archive {
    url: "https://github.com/llvm/llvm-project/releases/download/llvmorg-22.1.7/LLVM-22.1.7-win64.exe",
    sha256: "e091fcf965ce589c83c0f7c5356b2fcf3e658a8ec990bfcf79cce4389a0d1eb3",
    destination: "",
    kind: ArchiveKind::Nsis,
}];

/// 返回指定平台的 LLVM 官方归档清单。
pub fn archives(target: Target) -> &'static [Archive<'static>] {
    match target {
        Target::MacosArm64 => MACOS_ARM64,
        Target::LinuxX64 => LINUX_X64,
        Target::WindowsX64 => WINDOWS_X64,
    }
}

/// 安装并返回 LLVM 工具链根目录。
///
/// Windows 的 NSIS 文件仅由 7-Zip 作为归档读取，不会执行安装器。
///
/// # Errors
/// 当前宿主平台不受支持、下载/解包失败，或制品缺少必需工具时返回错误。
pub fn install(project: &Project, extractor: Option<&Path>) -> Result<PathBuf> {
    let target = Target::host()?;
    let profile = install_profile(
        project,
        "llvm",
        VERSION,
        target,
        archives(target),
        extractor,
        |staging| find_llvm_root(staging, target).is_some(),
    )?;
    find_llvm_root(&profile, target).ok_or_else(|| "LLVM 安装目录缺少必需工具".into())
}

/// 在暂存目录本身或其直接子目录中查找唯一的有效 LLVM 根目录。
fn find_llvm_root(staging: &Path, target: Target) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if valid_llvm_root(staging, target) {
        candidates.push(staging.to_path_buf());
    }
    let entries = fs::read_dir(staging).ok()?;
    let mut children = entries
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect::<Vec<_>>();
    children.sort();
    candidates.extend(
        children
            .into_iter()
            .filter(|path| valid_llvm_root(path, target)),
    );
    (candidates.len() == 1).then(|| candidates.remove(0))
}

fn valid_llvm_root(root: &Path, target: Target) -> bool {
    let bin = root.join("bin");
    required_tools(target)
        .iter()
        .all(|name| bin.join(name).is_file())
}

fn required_tools(target: Target) -> &'static [&'static str] {
    match target {
        Target::MacosArm64 | Target::LinuxX64 => &[
            "clang",
            "clang++",
            "clang-format",
            "clang-tidy",
            "llvm-cov",
            "llvm-profdata",
        ],
        Target::WindowsX64 => &[
            "clang.exe",
            "clang++.exe",
            "clang-cl.exe",
            "clang-format.exe",
            "clang-tidy.exe",
            "llvm-cov.exe",
            "llvm-profdata.exe",
            "lld-link.exe",
        ],
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{ArchiveKind, Target, VERSION, archives, find_llvm_root, valid_llvm_root};

    #[test]
    fn presets_pin_all_three_official_assets() {
        let cases = [
            (
                Target::MacosArm64,
                "https://github.com/llvm/llvm-project/releases/download/llvmorg-22.1.7/LLVM-22.1.7-macOS-ARM64.tar.xz",
                "4177245188b0a30a6539c96b361dea56f253485756bfd8927a6a59e7301e7806",
                ArchiveKind::Tar,
            ),
            (
                Target::LinuxX64,
                "https://github.com/llvm/llvm-project/releases/download/llvmorg-22.1.7/LLVM-22.1.7-Linux-X64.tar.xz",
                "edb0522b41e261819c06ea437d249f9b8acfa413d3805bc9920eec6fb76ff830",
                ArchiveKind::Tar,
            ),
            (
                Target::WindowsX64,
                "https://github.com/llvm/llvm-project/releases/download/llvmorg-22.1.7/LLVM-22.1.7-win64.exe",
                "e091fcf965ce589c83c0f7c5356b2fcf3e658a8ec990bfcf79cce4389a0d1eb3",
                ArchiveKind::Nsis,
            ),
        ];

        assert_eq!(VERSION, "22.1.7");
        for (target, url, sha256, kind) in cases {
            let [archive] = archives(target) else {
                panic!("每个平台应恰有一个 LLVM 归档");
            };
            assert_eq!(archive.url, url);
            assert_eq!(archive.sha256, sha256);
            assert_eq!(archive.destination, "");
            assert_eq!(archive.kind, kind);
            assert_eq!(archive.sha256.len(), 64);
            assert!(archive.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()));
        }
    }

    #[test]
    fn root_selection_accepts_staging_root_or_one_direct_child()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = TempDir::new("root-selection")?;
        let direct = temp.path().join("direct");
        write_tools(&direct, Target::LinuxX64)?;
        assert_eq!(
            find_llvm_root(&direct, Target::LinuxX64),
            Some(direct.clone())
        );

        let nested = temp.path().join("nested");
        let child = nested.join("LLVM-22.1.7-Linux-X64");
        write_tools(&child, Target::LinuxX64)?;
        assert_eq!(find_llvm_root(&nested, Target::LinuxX64), Some(child));

        let windows = temp.path().join("windows");
        write_tools(&windows, Target::WindowsX64)?;
        assert!(valid_llvm_root(&windows, Target::WindowsX64));
        assert!(!valid_llvm_root(&windows, Target::LinuxX64));
        Ok(())
    }

    #[test]
    fn root_selection_rejects_invalid_or_ambiguous_tool_trees()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = TempDir::new("root-validation")?;
        let invalid = temp.path().join("invalid");
        fs::create_dir_all(invalid.join("bin"))?;
        assert!(!valid_llvm_root(&invalid, Target::LinuxX64));
        assert_eq!(find_llvm_root(&invalid, Target::LinuxX64), None);

        let ambiguous = temp.path().join("ambiguous");
        let first = ambiguous.join("a");
        let second = ambiguous.join("b");
        write_tools(&first, Target::LinuxX64)?;
        write_tools(&second, Target::LinuxX64)?;
        assert_eq!(find_llvm_root(&ambiguous, Target::LinuxX64), None);
        Ok(())
    }

    fn write_tools(root: &Path, target: Target) -> std::io::Result<()> {
        let bin = root.join("bin");
        fs::create_dir_all(&bin)?;
        for name in super::required_tools(target) {
            fs::write(bin.join(name), b"stub")?;
        }
        Ok(())
    }

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> std::io::Result<Self> {
            let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "yuki-xtask-llvm-{name}-{}-{serial}",
                std::process::id()
            ));
            fs::create_dir_all(&path)?;
            Ok(Self(path))
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
