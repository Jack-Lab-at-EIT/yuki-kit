//! 管理锁定开发工具的互斥锁、原子暂存与按需安装。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use yuki_platform::host::{HOST_ARCH, HOST_OS_NAME, executable_name};
use yuki_platform::is_windows_device_name;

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
const COMPLETE_MARKER: &str = ".complete";
static NEXT_STAGING_ID: AtomicU64 = AtomicU64::new(0);

/// 安装并缓存一个由调用者构建的工具目录。
///
/// `name` 与 `identity` 使用小写 ASCII 字母、数字、点、下划线或连字符，且必须以
/// 字母或数字开头。这个规范形式可避免大小写不敏感文件系统上的缓存路径别名。
/// 缓存位于 `cache_root/installations/tools/name/identity`，完成标记写入 `.complete`；标记内容为
/// `identity`。锁位于 `cache_root/installations/locks`。调用者负责选择稳定的工具名和制品标识，
/// 并在闭包中完成下载、校验与解包。该工具的缓存目录由本 API 独占管理，其他代码
/// 不应修改已发布内容。完成的缓存无需取锁；若安装被打断，重试同一制品时持锁
/// 清理其暂存目录。标记表示闭包成功完成，使用者可以另行校验已缓存文件。
///
/// # Errors
/// 名称或制品标识不是可移植的单一路径组件、获取锁超时、安装失败或发布失败时返回错误。
pub fn install_directory_in(
    cache_root: &Path,
    name: &str,
    identity: &str,
    install: impl FnOnce(&Path) -> Result,
) -> Result<PathBuf> {
    install_directory_checked_in(cache_root, name, identity, |_| true, install)
}

/// 在 [`install_directory_in`] 的默认布局中额外校验已缓存目录和安装结果。
///
/// `valid` 的调用时机与约束见 [`install_directory_checked_at`]。
///
/// # Errors
/// 路径组件无效、获取锁超时、安装失败、候选校验失败或发布失败时返回错误。
pub fn install_directory_checked_in(
    cache_root: &Path,
    name: &str,
    identity: &str,
    valid: impl Fn(&Path) -> bool,
    install: impl FnOnce(&Path) -> Result,
) -> Result<PathBuf> {
    let installations = cache_root.join("installations");
    install_directory_checked_at(
        &installations.join("tools"),
        &installations.join("locks"),
        name,
        identity,
        valid,
        install,
    )
}

/// 在调用者指定的工具目录和锁目录中校验并按需安装。
///
/// 缓存位于 `tools_dir/name/identity`，锁文件为 `locks_dir/name.lock`。路径组件约束、
/// `.complete` 内容和暂存清理规则同 [`install_directory_in`]。两个根路径相对当前目录
/// 解析，须由调用者提供可信且一致的路径，确保锁目录与各工具子目录互不包含，
/// 避免大小写、符号链接或 `..` 别名。所有写者须共用相同的锁路径与有效性规则。
///
/// 标记匹配时先无锁调用 `valid`，未命中则持锁复查。仍无效才调用 `install`，再对暂存
/// 目录调用 `valid`，通过后才写标记并替换旧目录。校验须只读、可重复，不能依赖
/// 目录名或完成标记。安装或校验失败保留原目录，替换期间若重命名失败可重试安装。
///
/// # Errors
/// 路径组件无效、工具子目录与锁目录按路径重叠、获取锁超时、安装失败、候选校验失败
/// 或发布失败时返回错误。
pub fn install_directory_checked_at(
    tools_dir: &Path,
    locks_dir: &Path,
    name: &str,
    identity: &str,
    valid: impl Fn(&Path) -> bool,
    install: impl FnOnce(&Path) -> Result,
) -> Result<PathBuf> {
    validate_cache_component("工具名", name)?;
    validate_cache_component("制品标识", identity)?;

    let parent = tools_dir.join(name);
    if parent.starts_with(locks_dir) || locks_dir.starts_with(&parent) {
        return Err("安装锁目录与工具子目录重叠".into());
    }
    let destination = parent.join(identity);
    if completed_install(&destination, identity)? && valid(&destination) {
        return Ok(destination);
    }
    let _lock = install_lock_in(locks_dir, name)?;
    if completed_install(&destination, identity)? && valid(&destination) {
        return Ok(destination);
    }

    fs::create_dir_all(&parent)?;
    let staging_path = parent.join(format!(".{identity}.staging"));
    remove_unpublished_path(&staging_path)?;
    fs::create_dir(&staging_path)?;
    let staging = Staging { path: staging_path };
    install(staging.path())?;
    if !valid(staging.path()) {
        return Err(format!("安装结果缺少必需文件：{name} {identity}").into());
    }
    let marker_path = staging.path().join(COMPLETE_MARKER);
    let mut marker_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(marker_path)?;
    marker_file.write_all(identity.as_bytes())?;
    marker_file.sync_all()?;
    drop(marker_file);

    remove_unpublished_path(&destination)?;
    fs::rename(staging.path(), &destination)?;
    Ok(destination)
}

fn validate_cache_component(label: &str, value: &str) -> Result {
    let valid_chars = value.bytes().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_' | b'.')
    });
    let starts_alphanumeric = value
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric);
    if !starts_alphanumeric || value.ends_with('.') || !valid_chars || is_windows_device_name(value)
    {
        return Err(format!("{label}不是可移植的单一路径组件：{value:?}").into());
    }
    Ok(())
}

fn completed_install(destination: &Path, identity: &str) -> Result<bool> {
    match fs::symlink_metadata(destination) {
        Ok(metadata) if !metadata.is_dir() => return Ok(false),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    }
    let marker = destination.join(COMPLETE_MARKER);
    match fs::symlink_metadata(&marker) {
        Ok(metadata) if !metadata.is_file() => return Ok(false),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    }
    let contents = match fs::read(marker) {
        Ok(contents) => contents,
        // 另一进程可能刚移除未完成目录，命中检查应等待锁后复查。
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    if contents == identity.as_bytes() {
        return Ok(true);
    }
    if contents.eq_ignore_ascii_case(identity.as_bytes()) {
        return Err(format!("缓存标记与请求标识 {identity:?} 仅大小写不同，拒绝覆盖").into());
    }
    Ok(false)
}

fn remove_unpublished_path(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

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
    acquire_lock(&locks_dir.join(format!("{name}.lock")), LOCK_TIMEOUT)
}

fn acquire_lock(path: &Path, timeout: Duration) -> Result<InstallLock> {
    let started = Instant::now();
    let timed_out = || {
        io::Error::new(
            io::ErrorKind::TimedOut,
            format!("等待安装锁超时（{}）", path.display()),
        )
    };
    loop {
        if started.elapsed() >= timeout {
            return Err(timed_out().into());
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        match file.try_lock() {
            Ok(()) if started.elapsed() >= timeout => return Err(timed_out().into()),
            Ok(()) => return Ok(InstallLock { _file: file }),
            Err(std::fs::TryLockError::WouldBlock) => {
                let remaining = timeout.saturating_sub(started.elapsed());
                drop(file);
                std::thread::sleep(
                    (remaining / 2).clamp(Duration::from_millis(1), Duration::from_millis(200)),
                );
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

#[cfg(all(test, not(miri)))]
mod directory_install_tests {
    use std::fs;
    use std::io;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use super::{Staging, install_directory_checked_at, install_directory_in, install_lock_in};
    use crate::Result;

    fn fixture() -> Result<Staging> {
        Ok(Staging::create(
            &std::env::temp_dir(),
            "yuki-xtask-directory-cache",
        )?)
    }

    #[test]
    fn caches_completed_install_and_retries_after_failure() -> Result {
        let fixture = fixture()?;
        let cache_root = fixture.path().join("cache");
        let cargo_cache = cache_root.join("tools/solver/v1");
        fs::create_dir_all(&cargo_cache)?;
        fs::write(cargo_cache.join("payload"), "cargo-tool")?;
        let calls = AtomicUsize::new(0);
        let installed = install_directory_in(&cache_root, "solver", "v1", |path| {
            calls.fetch_add(1, Ordering::SeqCst);
            fs::write(path.join("payload"), "ready")?;
            Ok(())
        })?;
        assert_eq!(fs::read(installed.join("payload"))?, b"ready");
        assert_eq!(fs::read(installed.join(".complete"))?, b"v1");
        assert_eq!(fs::read(cargo_cache.join("payload"))?, b"cargo-tool");

        let cached = install_directory_in(&cache_root, "solver", "v1", |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })?;
        assert_eq!(cached, installed);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let failed = install_directory_in(&cache_root, "solver", "v2", |path| {
            fs::write(path.join("partial"), "not published")?;
            Err("deliberate installer failure".into())
        });
        assert!(failed.is_err());
        assert!(!cache_root.join("installations/tools/solver/v2").exists());
        assert_eq!(fs::read(installed.join("payload"))?, b"ready");

        let retried = install_directory_in(&cache_root, "solver", "v2", |path| {
            fs::write(path.join("payload"), "retried")?;
            Ok(())
        })?;
        assert_eq!(fs::read(retried.join("payload"))?, b"retried");
        Ok(())
    }

    #[test]
    fn completed_cache_hit_does_not_wait_for_installation_lock() -> Result {
        let fixture = fixture()?;
        let cache_root = fixture.path().join("warm-cache");
        let expected = cache_root.join("solver/v1");
        fs::create_dir_all(&expected)?;
        fs::write(expected.join(".complete"), "v1")?;
        fs::write(expected.join("payload"), "ready")?;
        let locks = cache_root.join("locks");
        let lock = install_lock_in(&locks, "solver")?;
        let (completed, result) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let cached = install_directory_checked_at(
                &cache_root,
                &locks,
                "solver",
                "v1",
                |path| path.join("payload").is_file(),
                |_| Err("完成的缓存应直接复用".into()),
            );
            let _ = completed.send(cached.map_err(|error| error.to_string()));
        });
        let before_unlock = result.recv_timeout(Duration::from_secs(2));
        drop(lock);
        handle
            .join()
            .map_err(|_| io::Error::other("缓存读取线程异常退出"))?;
        assert_eq!(before_unlock??, expected);
        Ok(())
    }

    #[test]
    fn concurrent_repairs_recheck_marked_cache_under_lock() -> Result {
        let fixture = fixture()?;
        let tools = fixture.path().join("tools");
        let locks = tools.join("locks");
        let destination = tools.join("solver/v1");
        fs::create_dir_all(&destination)?;
        fs::write(destination.join(".complete"), "v1")?;
        let lock = install_lock_in(&locks, "solver")?;
        let (checked, observations) = mpsc::channel();
        let calls = Arc::new(AtomicUsize::new(0));
        let mut workers = Vec::new();
        for reader in 0..2 {
            let tools = tools.clone();
            let locks = locks.clone();
            let calls = Arc::clone(&calls);
            let checked = checked.clone();
            workers.push(std::thread::spawn(move || {
                install_directory_checked_at(
                    &tools,
                    &locks,
                    "solver",
                    "v1",
                    |path| {
                        let valid = path.join("payload").is_file();
                        let _ = checked.send((reader, valid));
                        valid
                    },
                    |path| {
                        calls.fetch_add(1, Ordering::SeqCst);
                        fs::write(path.join("payload"), "ready")?;
                        Ok(())
                    },
                )
                .map_err(|error| error.to_string())
            }));
        }
        // 先让两个读者都看到缺少文件的旧目录，再放行修复。
        drop(checked);
        let timeout = Duration::from_secs(2);
        let mut initial = [
            observations.recv_timeout(timeout)?,
            observations.recv_timeout(timeout)?,
        ];
        initial.sort_unstable();
        assert_eq!(initial, [(0, false), (1, false)]);
        drop(lock);
        for worker in workers {
            let path = worker
                .join()
                .map_err(|_| io::Error::other("修复线程异常退出"))??;
            assert_eq!(path, destination);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        // 持锁复查旧目录、校验暂存目录、第二个读者持锁复查新目录。
        let checks: Vec<_> = observations.into_iter().map(|(_, valid)| valid).collect();
        assert_eq!(checks, [false, true, true]);
        assert_eq!(fs::read(destination.join(".complete"))?, b"v1");
        assert_eq!(fs::read(destination.join("payload"))?, b"ready");
        Ok(())
    }

    #[test]
    fn invalid_candidate_cleans_staging_without_publishing_or_replacing() -> Result {
        let fixture = fixture()?;
        let tools = fixture.path();
        let locks = tools.join("locks");
        let parent = tools.join("solver");
        fs::create_dir_all(parent.join("v1"))?;
        fs::write(parent.join("v1/.complete"), "v1")?;
        fs::write(parent.join("v1/old"), "keep")?;
        for identity in ["v1", "v2"] {
            let result = install_directory_checked_at(
                tools,
                &locks,
                "solver",
                identity,
                |path| path.join("payload").is_file(),
                |path| {
                    fs::write(path.join("partial"), "incomplete")?;
                    Ok(())
                },
            );
            assert_eq!(
                result.err().ok_or("候选目录未被拒绝")?.to_string(),
                format!("安装结果缺少必需文件：solver {identity}")
            );
            assert!(!parent.join(format!(".{identity}.staging")).exists());
        }
        assert_eq!(fs::read(parent.join("v1/old"))?, b"keep");
        assert_eq!(fs::read(parent.join("v1/.complete"))?, b"v1");
        assert!(!parent.join("v2").exists());
        Ok(())
    }

    #[test]
    fn rejects_overlapping_lock_layout_before_writing() -> Result {
        let fixture = fixture()?;
        let tools = fixture.path().join("tools");
        for locks in [tools.clone(), tools.join("locks"), tools.join("locks/v1")] {
            assert!(
                install_directory_checked_at(&tools, &locks, "locks", "v1", |_| true, |_| Ok(()),)
                    .is_err()
            );
        }
        assert!(!tools.exists());
        Ok(())
    }

    #[test]
    fn recovers_incomplete_destination_and_owned_staging_only() -> Result {
        let fixture = fixture()?;
        let cache_root = fixture.path().join("recovery-cache");
        let parent = cache_root.join("installations/tools/solver");
        fs::create_dir_all(parent.join("v1"))?;
        fs::write(parent.join("v1/partial"), "stale")?;
        let stale = parent.join(".v1.staging");
        let unrelated = parent.join(".v2.staging");
        fs::create_dir(&stale)?;
        fs::create_dir(&unrelated)?;

        let installed = install_directory_in(&cache_root, "solver", "v1", |path| {
            fs::write(path.join("payload"), "complete")?;
            Ok(())
        })?;
        assert!(!stale.exists());
        assert!(unrelated.is_dir());
        assert!(!installed.join("partial").exists());
        assert_eq!(fs::read(installed.join("payload"))?, b"complete");
        Ok(())
    }

    #[test]
    fn rejects_nonportable_or_escaping_components() -> Result {
        let fixture = fixture()?;
        let cache_root = fixture.path().join("invalid-cache");
        for (name, identity) in [
            ("../escape", "v1"),
            ("solver", "../escape"),
            ("CON", "v1"),
            ("solver", "bad/name"),
            ("Solver", "v1"),
            ("solver", ".complete"),
        ] {
            assert!(install_directory_in(&cache_root, name, identity, |_| Ok(())).is_err());
        }
        assert!(!cache_root.exists());
        Ok(())
    }

    #[test]
    fn refuses_case_aliased_completed_cache() -> Result {
        let fixture = fixture()?;
        let cache_root = fixture.path().join("case-alias-cache");
        let destination = cache_root.join("installations/tools/solver/v1");
        fs::create_dir_all(&destination)?;
        fs::write(destination.join(".complete"), "V1")?;
        fs::write(destination.join("payload"), "keep")?;

        assert!(install_directory_in(&cache_root, "solver", "v1", |_| Ok(())).is_err());
        assert_eq!(fs::read(destination.join("payload"))?, b"keep");
        Ok(())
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
/// 已校验的缓存直接复用。未命中时按文件名在目标父目录的
/// `.yuki-download-locks` 中持久保留锁文件，等待同目标下载后复查缓存。
/// 此目录名保留给锁使用，不能作为新的下载文件名。
/// 等锁和启动下载共用超时预算，最终校验与发布不受此时限约束。
///
/// # Errors
/// 等锁或下载超时、下载失败、SHA-256 不匹配或重命名失败时返回错误，且不污染已有目标文件。
#[cfg(feature = "download")]
pub fn download_and_verify(
    project: &Project,
    url: &str,
    destination: &Path,
    expected_sha256: &str,
    timeout: Duration,
) -> Result {
    let started = Instant::now();
    let destination = std::path::absolute(destination)?;
    if destination.is_file() && verify_sha256(&destination, expected_sha256).is_ok() {
        return Ok(());
    }
    download_after_miss(
        project,
        url,
        &destination,
        expected_sha256,
        started,
        timeout,
    )
}

#[cfg(feature = "download")]
fn download_after_miss(
    project: &Project,
    url: &str,
    destination: &Path,
    expected_sha256: &str,
    started: Instant,
    timeout: Duration,
) -> Result {
    let parent = destination.parent().ok_or("下载目标路径缺少父目录")?;
    let file_name = destination.file_name().ok_or("下载目标路径缺少文件名")?;
    const LOCK_DIRECTORY: &str = ".yuki-download-locks";
    if file_name.eq_ignore_ascii_case(LOCK_DIRECTORY) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "下载目标与锁目录同名").into());
    }
    let locks = parent.join(LOCK_DIRECTORY);
    fs::create_dir_all(&locks)?;
    let _lock = acquire_lock(
        &locks.join(file_name),
        timeout.saturating_sub(started.elapsed()),
    )?;
    if destination.is_file() && verify_sha256(destination, expected_sha256).is_ok() {
        return Ok(());
    }
    let staging = Staging::create(parent, "download")?;
    let pending = staging.path().join(file_name);

    let mut cmd = project.command("curl");
    cmd.args(["-fsSL", "--retry", "3", "--output"])
        .arg(&pending)
        .arg(url);
    let remaining = timeout.saturating_sub(started.elapsed());
    if remaining.is_zero() {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("下载超时：{}", destination.display()),
        )
        .into());
    }
    command::timed(&mut cmd, remaining)?;
    verify_sha256(&pending, expected_sha256)?;
    fs::rename(&pending, destination)?;
    Ok(())
}

#[cfg(all(test, feature = "download"))]
mod tests {
    use super::sha256_bytes;

    #[cfg(not(miri))]
    #[test]
    fn rechecks_publication_between_cache_miss_and_lock_acquisition() -> crate::Result {
        use super::{Duration, Instant, Project, Staging, download_after_miss};
        let fixture = Staging::create(&std::env::temp_dir(), "download-recheck")?;
        let project = Project::from_root(fixture.path().to_owned())?;
        let destination = fixture.path().join("asset");
        // 精确构造另一写者在首次未命中后完成发布的状态，不依赖线程调度。
        std::fs::write(&destination, b"published")?;
        download_after_miss(
            &project,
            "file:///missing",
            &destination,
            &sha256_bytes(b"published"),
            Instant::now(),
            Duration::from_secs(5),
        )?;
        assert!(fixture.path().join(".yuki-download-locks/asset").is_file());
        assert_eq!(std::fs::read(destination)?, b"published");
        Ok(())
    }

    #[test]
    #[cfg(not(miri))]
    fn file_digest_handles_known_input_multiple_reads_and_missing_files() -> crate::Result {
        use super::{Staging, sha256_file};

        let fixture = Staging::create(&std::env::temp_dir(), "file-digest")?;
        let file = fixture.path().join("sample.bin");
        assert_eq!(
            sha256_file(&file).err().map(|error| error.kind()),
            Some(std::io::ErrorKind::NotFound)
        );
        std::fs::write(&file, b"panta")?;
        assert_eq!(
            sha256_file(&file)?,
            "40fb6f5cbab6a2ac4a8da4171e991f5b3474b296a259d78fb12111ffce243d56"
        );
        // 两个完整的 16 KiB 块后还有一个不同的尾字节。
        let mut bytes = vec![0xa5; 32 * 1024];
        bytes.push(0xff);
        std::fs::write(&file, &bytes)?;
        assert_eq!(sha256_file(&file)?, sha256_bytes(&bytes));
        Ok(())
    }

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
