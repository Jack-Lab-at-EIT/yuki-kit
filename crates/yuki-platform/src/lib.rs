//! 统一宿主信息及平台文件、进程和 SDK 原语。

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

pub mod budget;
#[cfg(all(feature = "crash-reporting", any(unix, windows)))]
#[allow(unsafe_code)]
pub mod crash;
pub mod execution;
pub mod filesystem;
pub mod host;
pub mod process;
#[cfg(feature = "sdk-discovery")]
pub mod sdk;

/// 判断完整 stem 是否命中传统 Windows DOS 设备名。
///
/// 输入须已按调用方既有规则切分 stem；函数仅执行 ASCII 大小写不敏感的精确匹配。
pub fn is_dos_device_name(stem: &str) -> bool {
    let stem = stem.to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| {
                matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
            })
}

/// 判断完整 Windows 路径组件是否为保留设备名，包含带空格和上标数字的扩展写法。
///
/// 函数按首个点切分 stem、去除 stem 末尾空格并忽略 ASCII 大小写。
pub fn is_windows_device_name(component: &str) -> bool {
    let stem = component
        .split_once('.')
        .map_or(component, |(stem, _)| stem)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    is_dos_device_name(&stem)
        || matches!(stem.as_str(), "CONIN$" | "CONOUT$")
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| matches!(suffix, "¹" | "²" | "³"))
}

/// 可用于比较文件替换前身份的设备号与 inode。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileIdentity {
    device: u64,
    inode: u64,
}

/// 从元数据读取文件身份；Unix 返回设备号和 inode，其他平台返回 `None`。
pub fn file_identity(metadata: &std::fs::Metadata) -> Option<FileIdentity> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(FileIdentity {
            device: metadata.dev(),
            inode: metadata.ino(),
        })
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        None
    }
}

#[cfg(feature = "file-publication")]
pub mod file_publication;

/// 规范化现存路径并检查其是否位于根内时的失败。
#[derive(Debug)]
pub enum ContainmentError {
    /// 目标不存在或因其他文件系统错误无法规范化。
    Io(io::Error),
    /// 目标已规范化，但其路径不在给定根下；携带实际规范化路径。
    NotContained(PathBuf),
}

impl fmt::Display for ContainmentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::NotContained(path) => write!(f, "{}", path.display()),
        }
    }
}

impl std::error::Error for ContainmentError {}

/// 规范化现存目标，并检查其是否位于已规范化的根之下。
///
/// `canonical_root` 必须已由调用方规范化；`path` 必须指向现存文件系统对象。
/// 路径无法规范化时返回 `Io`，越界时返回实际规范化目标路径。
pub fn canonicalize_within(
    canonical_root: &Path,
    path: &Path,
) -> Result<PathBuf, ContainmentError> {
    let canonical = path.canonicalize().map_err(ContainmentError::Io)?;
    if canonical.starts_with(canonical_root) {
        Ok(canonical)
    } else {
        Err(ContainmentError::NotContained(canonical))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_dir() -> std::io::Result<PathBuf> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("yuki-platform-{}-{id}", std::process::id()));
        std::fs::create_dir(&path)?;
        Ok(path)
    }

    #[test]
    fn preserves_distinct_device_name_contracts() {
        assert!(is_dos_device_name("con"));
        assert!(!is_dos_device_name("CON "));
        assert!(!is_dos_device_name("COM¹"));
        assert!(is_windows_device_name("CON .vtu"));
        assert!(is_windows_device_name("COM¹.vtu"));
        assert!(is_windows_device_name("CONIN$.vtu"));
        assert!(!is_windows_device_name("COM10.vtu"));
    }

    #[test]
    fn canonicalizes_existing_paths_and_reports_escape() -> std::io::Result<()> {
        let base = temp_dir()?;
        let root = base.join("root");
        let outside = base.join("outside");
        std::fs::create_dir(&root)?;
        std::fs::create_dir(&outside)?;
        std::fs::write(root.join("inside"), b"ok")?;
        std::fs::write(outside.join("outside"), b"ok")?;
        let canonical_root = root.canonicalize()?;
        assert!(matches!(
            canonicalize_within(&canonical_root, &root.join("inside")),
            Ok(path) if path == canonical_root.join("inside")
        ));
        assert!(matches!(
            canonicalize_within(&canonical_root, &outside.join("outside")),
            Err(ContainmentError::NotContained(_))
        ));
        assert!(matches!(
            canonicalize_within(&canonical_root, &root.join("missing")),
            Err(ContainmentError::Io(_))
        ));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.join("outside"), root.join("escape"))?;
            assert!(matches!(
                canonicalize_within(&canonical_root, &root.join("escape")),
                Err(ContainmentError::NotContained(_))
            ));
            std::os::unix::fs::symlink(&outside, root.join("linked-dir"))?;
            let actual = outside.join("outside").canonicalize()?;
            assert!(matches!(
                canonicalize_within(&canonical_root, &root.join("linked-dir/outside")),
                Err(ContainmentError::NotContained(path)) if path == actual
            ));
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;

            // Junction 无需创建 Windows 符号链接的系统权限，CI 可直接复现。
            let result = std::process::Command::new("cmd.exe")
                .current_dir(&base)
                .env("PANTA_TEST_JUNCTION_TARGET", &outside)
                .args(["/d", "/v:off", "/c"])
                .raw_arg(r#"mklink /j root\escape "%PANTA_TEST_JUNCTION_TARGET%""#)
                .output()?;
            assert!(
                result.status.success(),
                "创建 junction 失败：{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let junction = root.join("escape");
            assert!(matches!(
                canonicalize_within(&canonical_root, &junction.join("outside")),
                Err(ContainmentError::NotContained(_))
            ));
            std::fs::remove_dir(junction)?;
        }
        std::fs::remove_dir_all(base)
    }
}
