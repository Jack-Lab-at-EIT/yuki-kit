//! 管理锁定开发工具的互斥锁、原子暂存与按需安装。

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use yuki_platform::host::{HOST_ARCH, HOST_OS_NAME, executable_name};

use crate::paths::Project;
use crate::{Result, command};

/// 组织统一锁定的 nightly 工具链版本（供 Miri / ASan 等动态诊断使用）。
pub const NIGHTLY: &str = "nightly-2026-11-19";

/// 锁定的 `cargo-deny` 工具规格。
pub const CARGO_DENY: CargoTool = CargoTool {
    crate_name: "cargo-deny",
    binary_name: "cargo-deny",
    version: "0.22.3",
};

/// 锁定的 `cargo-llvm-cov` 工具规格。
pub const LLVM_COV: CargoTool = CargoTool {
    crate_name: "cargo-llvm-cov",
    binary_name: "cargo-llvm-cov",
    version: "0.9.1",
};

const LOCK_TIMEOUT: Duration = Duration::from_secs(120);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(900);
static NEXT_STAGING_ID: AtomicU64 = AtomicU64::new(0);

/// 可通过 `cargo install --locked` 安装的锁定外部工具规格。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CargoTool {
    /// crates.io 上的 crate 名称。
    pub crate_name: &'static str,
    /// 安装后的可执行文件名（不含 `.exe` 后缀）。
    pub binary_name: &'static str,
    /// 锁定的精确版本号。
    pub version: &'static str,
}

impl CargoTool {
    /// 返回锁定工具的可执行文件路径；若缓存中尚未安装则原子安装至 `.toolchain/tools/`。
    ///
    /// # Errors
    /// 获取安装锁超时、安装失败或原子发布失败时返回错误。
    pub fn install(self, project: &Project) -> Result<PathBuf> {
        let dir = project
            .cache()
            .join("tools")
            .join(self.crate_name)
            .join(format!("{}-{HOST_OS_NAME}-{HOST_ARCH}", self.version));
        let binary = dir.join("bin").join(executable_name(self.binary_name));
        if binary.is_file() {
            return Ok(binary);
        }

        let _lock = install_lock(project, self.crate_name)?;
        if binary.is_file() {
            return Ok(binary);
        }

        let parent = dir.parent().ok_or("工具安装目录缺少父路径")?;
        fs::create_dir_all(parent)?;
        let staging = Staging::create(parent, self.crate_name)?;
        let mut cmd = project.cargo();
        cmd.args([
            "install",
            "--locked",
            "--version",
            &format!("={}", self.version),
            "--root",
        ])
        .arg(std::path::absolute(staging.path())?)
        .arg(self.crate_name);
        command::timed(&mut cmd, INSTALL_TIMEOUT)?;
        if !staging
            .path()
            .join("bin")
            .join(executable_name(self.binary_name))
            .is_file()
        {
            return Err(format!("安装未生成可执行文件 {}", self.binary_name).into());
        }

        match fs::remove_dir_all(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        fs::rename(staging.path(), &dir)?;
        Ok(binary)
    }
}

/// 进程间文件锁，进程退出（包括异常退出）时由操作系统自动释放。
pub struct InstallLock {
    _file: File,
}

/// 获取指定名称的仓库级安装互斥锁。
///
/// # Errors
/// 锁目录创建失败或等待锁超时时返回错误。
pub fn install_lock(project: &Project, name: &str) -> Result<InstallLock> {
    let locks_dir = project.cache().join("locks");
    install_lock_in(&locks_dir, name)
}

/// 获取指定目录中的进程互斥锁；锁文件会持久保留，不能删除或替换其 inode。
///
/// # Errors
/// 锁目录创建失败或等待锁超时时返回错误。
pub(crate) fn install_lock_in(locks_dir: &Path, name: &str) -> Result<InstallLock> {
    fs::create_dir_all(locks_dir)?;
    let path = locks_dir.join(format!("{name}.lock"));
    let started = Instant::now();
    loop {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        match file.try_lock() {
            Ok(()) => return Ok(InstallLock { _file: file }),
            Err(std::fs::TryLockError::WouldBlock) => {
                if started.elapsed() >= LOCK_TIMEOUT {
                    return Err(format!("等待安装锁超时（{}）", path.display()).into());
                }
                drop(file);
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
        }
    }
}

#[cfg(all(test, not(miri)))]
mod lock_tests {
    use std::path::PathBuf;
    use std::process::{Command, exit};

    use super::{Staging, install_lock_in};
    use crate::Result;

    #[test]
    fn lock_releases_after_abrupt_process_exit() -> Result {
        const CHILD_ENV: &str = "YUKI_XTASK_ABORT_LOCK_TEST";
        if let Some(path) = std::env::var_os(CHILD_ENV) {
            let _lock = install_lock_in(&PathBuf::from(path), "abrupt-exit")?;
            exit(23);
        }

        let fixture = Staging::create(&std::env::temp_dir(), "yuki-xtask-lock-test")?;
        let status = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "tools::lock_tests::lock_releases_after_abrupt_process_exit",
            ])
            .env(CHILD_ENV, fixture.path())
            .status()?;
        assert_eq!(
            status.code(),
            Some(23),
            "child exited while holding the lock"
        );
        assert!(fixture.path().join("abrupt-exit.lock").is_file());

        let _lock = install_lock_in(fixture.path(), "abrupt-exit")?;
        Ok(())
    }
}

/// 原子发布用的临时暂存目录；`Drop` 时自动清理未发布的残留目录。
pub struct Staging {
    path: PathBuf,
}

impl Staging {
    /// 在 `parent` 下创建唯一暂存目录。
    ///
    /// # Errors
    /// 目录创建失败时返回底层 I/O 错误。
    pub fn create(parent: &Path, label: &str) -> io::Result<Self> {
        fs::create_dir_all(parent)?;
        loop {
            let serial = NEXT_STAGING_ID.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".{label}.staging.{}-{serial}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }

    /// 返回暂存目录路径。
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// 计算字节切片的 SHA-256 小写十六进制摘要（需开启 `download` feature）。
#[cfg(feature = "download")]
pub fn sha256_bytes(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};

    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// 流式计算文件的 SHA-256 小写十六进制摘要（需开启 `download` feature）。
///
/// # Errors
/// 文件无法打开或读取失败时返回 I/O 错误。
#[cfg(feature = "download")]
pub fn sha256_file(path: &Path) -> io::Result<String> {
    use std::io::Read as _;

    use sha2::{Digest as _, Sha256};

    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 16 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

/// 校验文件的 SHA-256 摘要是否与 `expected_hex`（忽略大小写）一致（需开启 `download` feature）。
///
/// # Errors
/// 文件读取失败或摘要不匹配时返回可读错误说明。
#[cfg(feature = "download")]
pub fn verify_sha256(path: &Path, expected_hex: &str) -> Result {
    let actual = sha256_file(path)?;
    if !actual.eq_ignore_ascii_case(expected_hex.trim()) {
        return Err(format!(
            "SHA-256 校验失败（{}）：期望 {}，实际 {actual}",
            path.display(),
            expected_hex.trim()
        )
        .into());
    }
    Ok(())
}

/// 在给定超时内通过 `curl` 下载文件至同目录临时路径，校验 SHA-256 后原子落位至 `destination`。
///
/// 若目标文件已存在且校验通过，则直接复用不重复下载。
///
/// # Errors
/// 下载超时、失败、SHA-256 不匹配或重命名失败时返回错误，且不污染已有目标文件。
#[cfg(feature = "download")]
pub fn download_and_verify(
    project: &Project,
    url: &str,
    destination: &Path,
    expected_sha256: &str,
    timeout: Duration,
) -> Result {
    let destination = std::path::absolute(destination)?;
    if destination.is_file() && verify_sha256(&destination, expected_sha256).is_ok() {
        return Ok(());
    }
    let parent = destination.parent().ok_or("下载目标路径缺少父目录")?;
    fs::create_dir_all(parent)?;
    let staging = Staging::create(parent, "download")?;
    let file_name = destination.file_name().ok_or("下载目标路径缺少文件名")?;
    let pending = staging.path().join(file_name);

    let mut cmd = project.command("curl");
    cmd.args(["-fsSL", "--retry", "3", "--output"])
        .arg(&pending)
        .arg(url);
    command::timed(&mut cmd, timeout)?;
    verify_sha256(&pending, expected_sha256)?;
    fs::rename(&pending, destination)?;
    Ok(())
}

#[cfg(all(test, feature = "download"))]
mod tests {
    use super::sha256_bytes;

    #[test]
    fn computes_standard_sha256_hex_digest() {
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
