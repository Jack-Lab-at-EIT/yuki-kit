//! 按 feature 提供官方 LLVM 与 Qt 制品，安装只在显式调用时发生。

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use yuki_platform::host::{HOST_ARCH, HOST_OS, HostOs};

use crate::paths::Project;
use crate::tools::{Staging, download_and_verify, install_directory_checked_in, sha256_bytes};
use crate::{Result, command};

#[cfg(feature = "llvm")]
pub mod llvm;
#[cfg(feature = "qt")]
pub mod qt;

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(1800);
const EXTRACT_TIMEOUT: Duration = Duration::from_secs(1200);

/// 官方清单中支持的宿主平台。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    MacosArm64,
    LinuxX64,
    WindowsX64,
}

impl Target {
    /// 获取当前宿主对应的预编译制品目标。
    ///
    /// # Errors
    /// 未登记当前宿主组合时返回错误。
    pub fn host() -> Result<Self> {
        match (HOST_OS, HOST_ARCH) {
            (HostOs::Macos, "aarch64") => Ok(Self::MacosArm64),
            (HostOs::Linux, "x86_64") => Ok(Self::LinuxX64),
            (HostOs::Windows, "x86_64") => Ok(Self::WindowsX64),
            _ => Err(format!("未登记预编译制品：{HOST_OS:?}/{HOST_ARCH}").into()),
        }
    }

    fn cache_key(self) -> &'static str {
        match self {
            Self::MacosArm64 => "macos-aarch64",
            Self::LinuxX64 => "linux-x86_64",
            Self::WindowsX64 => "windows-x86_64",
        }
    }
}

/// 官方归档的解包方式。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveKind {
    Tar,
    SevenZip,
    Nsis,
}

/// 固定来源、摘要与解包位置的一份官方归档。
#[derive(Clone, Copy, Debug)]
pub struct Archive<'a> {
    pub url: &'a str,
    pub sha256: &'a str,
    /// 安装树内的解包位置，空字符串表示安装根目录。
    pub destination: &'a str,
    pub kind: ArchiveKind,
}

fn install_profile(
    project: &Project,
    name: &str,
    version: &str,
    target: Target,
    archives: &[Archive<'_>],
    extractor: Option<&Path>,
    valid: impl Fn(&Path) -> bool,
) -> Result<PathBuf> {
    let identity = profile_identity(version, target, archives);
    let extractor = extractor.map(std::path::absolute).transpose()?;
    install_directory_checked_in(project.cache(), name, &identity, valid, |root| {
        for archive in archives {
            install_archive(project, archive, root, extractor.as_deref())?;
        }
        Ok(())
    })
}

fn profile_identity(version: &str, target: Target, archives: &[Archive<'_>]) -> String {
    // 缓存身份覆盖所有会改变解包结果的清单字段。
    let mut manifest = String::new();
    for archive in archives {
        for field in [archive.url, archive.sha256, archive.destination] {
            manifest.push_str(field);
            manifest.push('\n');
        }
        manifest.push_str(match archive.kind {
            ArchiveKind::Tar => "tar\n",
            ArchiveKind::SevenZip => "7z\n",
            ArchiveKind::Nsis => "nsis\n",
        });
    }
    format!(
        "{version}-{}-{}",
        target.cache_key(),
        sha256_bytes(manifest.as_bytes())
    )
}

fn install_archive(
    project: &Project,
    archive: &Archive<'_>,
    root: &Path,
    extractor: Option<&Path>,
) -> Result {
    let temp = Staging::create(root, "archive")?;
    let file = archive
        .url
        .rsplit('/')
        .next()
        .ok_or("归档 URL 缺少文件名")?;
    let path = temp.path().join(file);
    let destination = root.join(archive.destination);
    fs::create_dir_all(&destination)?;
    let download_started = Instant::now();
    download_and_verify(
        project,
        archive.url,
        &path,
        archive.sha256,
        DOWNLOAD_TIMEOUT,
    )?;
    eprintln!(
        "[assets] {file}: {} bytes downloaded and verified in {:?}",
        fs::metadata(&path)?.len(),
        download_started.elapsed(),
    );
    let mut cmd = project.command(extractor.unwrap_or_else(|| match archive.kind {
        ArchiveKind::Tar => Path::new("tar"),
        ArchiveKind::SevenZip => Path::new("cmake"),
        ArchiveKind::Nsis => Path::new("7z"),
    }));
    match archive.kind {
        ArchiveKind::Tar => {
            cmd.arg("-xf").arg(path).arg("-C").arg(&destination);
        }
        ArchiveKind::SevenZip => {
            cmd.args(["-E", "tar", "xf"])
                .arg(path)
                .current_dir(&destination);
        }
        ArchiveKind::Nsis => {
            // 只提取归档载荷，避免运行安装器和卸载器。
            let mut output = OsString::from("-o");
            output.push(destination);
            cmd.args(["x", "-tNsis", "-y", "-bso0", "-bsp0"])
                .arg(path)
                .arg(output)
                .args(["-x!$PLUGINSDIR/*", "-x!Uninstall.exe"]);
        }
    }
    let extraction_started = Instant::now();
    command::timed(&mut cmd, EXTRACT_TIMEOUT)?;
    eprintln!(
        "[assets] {file}: extracted in {:?}",
        extraction_started.elapsed()
    );
    Ok(())
}

#[cfg(test)]
mod tests;
