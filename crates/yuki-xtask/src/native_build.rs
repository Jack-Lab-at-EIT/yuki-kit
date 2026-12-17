//! 原生构建目录的互斥写入与并发上限。

use std::fs::{self, File};
use std::io;
use std::path::Path;

/// 构建目录写锁，离开作用域时释放。
#[must_use]
pub struct BuildLock(File);

impl Drop for BuildLock {
    fn drop(&mut self) {
        // 并发启动子进程时，fork 到 exec 之间可能仍持有同一打开文件描述。
        let _ = self.0.unlock();
    }
}

/// 锁定可信构建目录。所有写者必须使用同一协议，持锁期间不得删除或替换目录及锁文件。
/// 调用方须持有返回的锁，直到该目录的写入结束。
///
/// # Errors
/// 创建目录、打开锁文件或获取锁失败时返回系统错误。
pub fn lock_build_tree(directory: &Path) -> io::Result<BuildLock> {
    fs::create_dir_all(directory)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.join(".yuki-build.lock"))?;
    file.lock()?;
    Ok(BuildLock(file))
}

/// 将请求的并发数限制在可用数量和上限内。未指定时使用上限，
/// 无效值或零按单进程处理，结果至少为一。
pub fn bounded_jobs(available: usize, maximum: usize, requested: Option<&str>) -> usize {
    requested
        .map_or(maximum, |value| value.parse::<usize>().unwrap_or(1))
        .min(maximum)
        .min(available)
        .max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_concurrent_jobs() {
        assert_eq!(bounded_jobs(8, 3, None), 3);
        assert_eq!(bounded_jobs(2, 3, Some("9")), 2);
        assert_eq!(bounded_jobs(8, 3, Some("2")), 2);
        assert_eq!(bounded_jobs(8, 3, Some("1")), 1);
        assert_eq!(bounded_jobs(8, 3, Some("0")), 1);
        assert_eq!(bounded_jobs(8, 3, Some("bad")), 1);
        assert_eq!(bounded_jobs(0, 0, None), 1);
    }

    #[cfg(not(miri))]
    #[test]
    fn competing_writer() -> io::Result<()> {
        if let Some(path) = std::env::var_os("YUKI_TEST_BUILD_LOCK") {
            let file = File::options().read(true).write(true).open(path)?;
            assert!(matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)));
        }
        Ok(())
    }

    #[cfg(not(miri))]
    #[test]
    fn locks_only_the_same_tree_until_released() -> Result<(), Box<dyn std::error::Error>> {
        let temp = crate::tools::Staging::create(&std::env::temp_dir(), "build-lock")?;
        let root = temp.path();
        let first = lock_build_tree(&root.join("debug"))?;
        let second = File::options()
            .read(true)
            .write(true)
            .open(root.join("debug/.yuki-build.lock"))?;
        assert!(matches!(
            second.try_lock(),
            Err(fs::TryLockError::WouldBlock)
        ));
        let output = std::process::Command::new(std::env::current_exe()?)
            .args(["--exact", "native_build::tests::competing_writer"])
            .env("YUKI_TEST_BUILD_LOCK", root.join("debug/.yuki-build.lock"))
            .output()?;
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{output:?}"
        );
        let independent = lock_build_tree(&root.join("release"))?;
        drop(first);
        second.try_lock()?;
        drop((second, independent));
        Ok(())
    }
}
