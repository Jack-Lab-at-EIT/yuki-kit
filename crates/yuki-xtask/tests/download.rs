#![cfg(all(feature = "download", not(miri)))]

//! 离线验证下载校验、暂存清理与已校验缓存复用。

use std::fs;
use std::path::Path;
use std::time::Duration;

use yuki_xtask::{Result, paths::Project, tools};

#[test]
fn download_rejects_bad_digest_preserves_old_file_and_reuses_verified_cache() -> Result {
    let fixture = tools::Staging::create(&std::env::temp_dir(), "download test")?;
    let root = fixture.path();
    let source = root.join("source files #1.txt");
    let destination = root.join("cache/downloaded file.txt");
    fs::create_dir(root.join("cache"))?;
    let source_bytes = b"verified local fixture";
    let old_bytes = b"keep existing content";
    fs::write(&source, source_bytes)?;
    fs::write(&destination, old_bytes)?;

    let project = Project::from_root(root.to_path_buf())?;
    let url = file_url(&source)?;
    let correct_digest = tools::sha256_bytes(source_bytes);
    let wrong_digest = tools::sha256_bytes(b"different content");

    let download = |digest: &str| {
        tools::download_and_verify(
            &project,
            &url,
            &destination,
            digest,
            Duration::from_secs(10),
        )
    };

    let error = download(&wrong_digest)
        .err()
        .ok_or("摘要不匹配时不应发布文件")?
        .to_string();
    assert!(
        error.contains("SHA-256 校验失败"),
        "unexpected error: {error}"
    );
    assert!(error.contains(&wrong_digest), "unexpected error: {error}");
    assert!(error.contains(&correct_digest), "unexpected error: {error}");
    assert_eq!(fs::read(&destination)?, old_bytes);
    assert_cache_clean(&destination)?;

    download(&correct_digest)?;
    assert_eq!(fs::read(&destination)?, source_bytes);
    assert_cache_clean(&destination)?;

    // 移除来源后仍能成功，说明复用了已校验的目标文件。
    fs::remove_file(&source)?;
    download(&correct_digest)?;
    assert_eq!(fs::read(&destination)?, source_bytes);
    assert_cache_clean(&destination)?;
    Ok(())
}

fn file_url(path: &Path) -> Result<String> {
    // 保留盘符，避免 Windows canonicalize 引入 curl 无法解析的扩展路径前缀。
    let path = std::path::absolute(path)?;
    let path = path.to_str().ok_or("测试路径不是 UTF-8")?;
    #[cfg(windows)]
    let path = path.replace('\\', "/");
    let mut url = String::from("file://");
    if !path.starts_with('/') {
        url.push('/');
    }
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~:".contains(&byte) {
            url.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            write!(url, "%{byte:02X}")?;
        }
    }
    Ok(url)
}

fn assert_cache_clean(destination: &Path) -> Result {
    let parent = destination.parent().ok_or("缺少缓存目录")?;
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        assert!(
            entry.path() == destination || entry.file_name() == ".yuki-download-locks",
            "缓存目录存在意外残留：{:?}",
            entry.path()
        );
    }
    Ok(())
}

#[test]
fn busy_destination_times_out_but_verified_cache_needs_no_lock() -> Result {
    let fixture = tools::Staging::create(&std::env::temp_dir(), "download-lock")?;
    let project = Project::from_root(fixture.path().to_owned())?;
    let locks = fixture.path().join(".yuki-download-locks");
    fs::create_dir(&locks)?;
    let lock = fs::File::create(locks.join("asset"))?;
    lock.lock()?;
    let destination = fixture.path().join("asset");
    fs::write(&destination, b"old")?;
    let fetch = |bytes: &[u8]| {
        tools::download_and_verify(
            &project,
            "file:///missing",
            &destination,
            &tools::sha256_bytes(bytes),
            Duration::from_millis(20),
        )
    };
    let error = fetch(b"new").err().ok_or("竞争时应超时")?;
    assert_eq!(
        error
            .downcast_ref::<std::io::Error>()
            .map(std::io::Error::kind),
        Some(std::io::ErrorKind::TimedOut)
    );
    assert!(error.to_string().contains("等待安装锁"));
    assert_eq!(fs::read(&destination)?, b"old");
    fetch(b"old")?;
    assert_cache_clean(&destination)
}

#[test]
fn lock_directory_name_is_rejected_without_creating_the_destination() -> Result {
    let fixture = tools::Staging::create(&std::env::temp_dir(), "download-name")?;
    let project = Project::from_root(fixture.path().to_owned())?;
    let destination = fixture.path().join(".yuki-download-locks");
    let error = tools::download_and_verify(
        &project,
        "file:///missing",
        &destination,
        &tools::sha256_bytes(b"data"),
        Duration::from_secs(1),
    )
    .err()
    .ok_or("锁目录不应成为下载目标")?;
    assert_eq!(
        error
            .downcast_ref::<std::io::Error>()
            .map(std::io::Error::kind),
        Some(std::io::ErrorKind::InvalidInput)
    );
    assert!(!destination.try_exists()?);
    Ok(())
}
