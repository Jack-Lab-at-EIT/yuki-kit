//! 独占创建的暂存目录与测试夹具。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// 持有一个新目录，析构时尽力递归删除原路径。父目录须可信且稳定，
/// 生命周期内不得复用原路径。异常终止进程不会执行清理。
#[derive(Debug)]
pub struct Staging {
    path: PathBuf,
}

impl Staging {
    /// 在系统临时目录下创建独立的测试目录。
    #[cfg(any(test, feature = "test-support"))]
    pub fn temporary() -> io::Result<Self> {
        Self::create(&std::env::temp_dir(), "test")
    }

    /// 在指定父目录下创建唯一目录。自动创建缺失的父目录，保留已有同名项。
    /// 标签不能含路径分隔符或冒号。创建失败返回 I/O 错误。
    pub fn create(parent: &Path, label: &str) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        if label.contains(['/', '\\', ':']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "非法暂存目录标签",
            ));
        }
        fs::create_dir_all(parent)?;
        loop {
            let serial = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".{label}.staging.{}-{serial}", std::process::id()));
            match Self::create_at(path) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                result => return result,
            }
        }
    }

    /// 在指定路径独占创建目录，父目录须已存在。冲突时返回错误，不接管已有目录。
    /// 相对路径在创建时绑定到当前工作目录。
    pub fn create_at(path: PathBuf) -> io::Result<Self> {
        let path = std::path::absolute(path)?;
        fs::create_dir(&path)?;
        Ok(Self { path })
    }

    /// 返回创建时的绝对路径。
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_existing_and_cleans_on_error() -> io::Result<()> {
        let root = Staging::temporary()?;
        let existing = root.path().join("已有 目录");
        fs::create_dir(&existing)?;
        let file = existing.join("keep");
        fs::write(&file, b"keep")?;
        assert_eq!(
            Staging::create_at(existing.clone()).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(Staging::create(&file, "test").is_err());
        assert!(Staging::create(root.path(), "a/../../escape").is_err());
        let candidate = existing.join("new");
        let fail = || -> io::Result<()> {
            let dir = Staging::create_at(candidate.clone())?;
            fs::write(dir.path().join("partial"), b"x")?;
            Err(io::Error::other("cancel"))
        };
        assert_eq!(fail().unwrap_err().to_string(), "cancel");
        assert!(!candidate.try_exists()?);
        assert_eq!(fs::read(file)?, b"keep");
        Ok(())
    }

    #[test]
    fn parallel_directories_are_independent() -> io::Result<()> {
        let root = Staging::temporary()?;
        std::thread::scope(|scope| {
            let create = || Staging::create(root.path(), "并行 test");
            let worker = scope.spawn(create);
            let first = create()?;
            let second = worker
                .join()
                .map_err(|_| io::Error::other("worker panic"))??;
            assert_eq!(second.path().parent(), Some(root.path()));
            assert_ne!(first.path(), second.path());
            drop(first);
            assert!(second.path().is_dir());
            Ok(())
        })
    }
}
