//! 宿主平台的文件权限与 Apple 文件树操作。

use std::io;
use std::path::Path;
use std::process::ExitStatus;

/// 设置 Unix 文件权限；非 Unix 平台不修改权限并返回成功。
pub fn set_unix_mode(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(path)?.permissions();
        permissions.set_mode(mode);
        std::fs::set_permissions(path, permissions)
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}

/// 创建目录。Unix 在创建时应用 `mode`，进程 umask 可以进一步限制权限。
/// 其他平台使用默认目录权限。目标已存在或创建失败时返回相应 I/O 错误。
pub fn create_dir_with_unix_mode(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(mode).create(path)
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
        std::fs::create_dir(path)
    }
}

/// 在 macOS 上使用 `/usr/bin/ditto` 复制文件树；其他平台返回 `Unsupported`。
pub fn copy_apple_item(source: &Path, target: &Path) -> io::Result<ExitStatus> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/ditto")
            .arg(source)
            .arg(target)
            .status()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (source, target);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ditto 仅在 macOS 上可用",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn creates_directory_and_applies_unix_mode() -> io::Result<()> {
        let root = loop {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("yuki-platform-mode-{}-{id}", std::process::id()));
            match create_dir_with_unix_mode(&path, 0o700) {
                Ok(()) => break path,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&root)?.permissions().mode() & 0o077, 0);
        }
        std::fs::remove_dir(&root)
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn apple_copy_is_unsupported_outside_macos() {
        let error = copy_apple_item(Path::new("source"), Path::new("target"))
            .expect_err("non-macOS must not invoke ditto");
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    }
}
