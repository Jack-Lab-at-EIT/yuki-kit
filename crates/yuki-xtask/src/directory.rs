//! 完整文件集合的目录发布。

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::tools::{self, Staging};
use yuki_platform::is_windows_device_name;

static NEXT_BACKUP_ID: AtomicU64 = AtomicU64::new(0);

/// 将命名文件集合发布为一个目录。
///
/// 调用期间父目录及祖先必须保持稳定，不能同时发布嵌套目录。
/// 同一父目录内通过此函数发布的写者共用进程间锁。文件先完整写入同一父目录下的暂存目录，随后通过两次目录重命名切换；
/// 因此切换期间目标路径可能短暂不存在，并不承诺无间隙原子替换。切换失败时会尝试恢复旧目录。若恢复也失败，旧目录备份会保留，
/// 错误中包含备份路径。发布成功后若备份清理失败，会保留备份并输出诊断，函数仍返回成功，因为新目录已经生效。
///
/// 文件名必须是无路径分隔符的单层文件名，不得为空、包含 Windows ADS、设备名、非法字符或尾随点/空格；大小写不敏感的别名也会被拒绝。
/// 拒绝空文件集合和符号链接目标。目标不存在时会创建父目录。
///
/// # Errors
/// 参数不合法、目标不是普通目录、锁/暂存/写入/重命名失败时返回错误。重命名切换失败且恢复旧目录也失败时，错误会指出仍保全的备份目录。
pub fn replace_directory_with_files(
    target: &Path,
    files: &BTreeMap<String, Vec<u8>>,
) -> crate::Result {
    validate_names(files)?;

    let raw_parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = target
        .file_name()
        .and_then(|part| part.to_str())
        .filter(|part| is_safe_file_name(part))
        .ok_or_else(|| format!("目标目录名无效：{}", target.display()))?;
    if name.eq_ignore_ascii_case(".yuki-xtask-locks")
        || name.eq_ignore_ascii_case(".yuki-download-locks")
    {
        return Err("目标目录名与 yuki-xtask 发布锁目录冲突".into());
    }
    fs::create_dir_all(raw_parent)?;
    let parent = fs::canonicalize(raw_parent)?;
    let target = parent.join(name);

    let _lock = tools::install_lock_in(&parent.join(".yuki-xtask-locks"), "directory-publish")?;

    replace_locked(&target, files, &mut |from, to| fs::rename(from, to))
}

fn validate_names(files: &BTreeMap<String, Vec<u8>>) -> crate::Result {
    if files.is_empty() {
        return Err("拒绝发布空目录".into());
    }
    let mut aliases = HashSet::with_capacity(files.len());
    for name in files.keys() {
        if !is_safe_file_name(name) {
            return Err(format!("非法的目录内文件名：{name:?}").into());
        }
        let alias = name.to_lowercase();
        if !aliases.insert(alias) {
            return Err(format!("目录内文件名存在大小写别名：{name:?}").into());
        }
    }
    Ok(())
}

fn is_safe_file_name(name: &str) -> bool {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
        || name
            .chars()
            .any(|character| matches!(character, '<' | '>' | '"' | '|' | '?' | '*'))
        || name.ends_with('.')
        || name.ends_with(' ')
        || name.chars().any(char::is_control)
        || Path::new(name).file_name().is_none_or(|part| part != name)
    {
        return false;
    }

    !is_windows_device_name(name)
}

fn replace_locked(
    target: &Path,
    files: &BTreeMap<String, Vec<u8>>,
    rename: &mut impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> crate::Result {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let label = target
        .file_name()
        .and_then(|part| part.to_str())
        .ok_or_else(|| format!("目标目录名无效：{}", target.display()))?;
    let staging = Staging::create(parent, label)?;
    for (name, contents) in files {
        let destination = staging.path().join(name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destination)
            .map_err(|error| format!("创建暂存文件 {} 失败：{error}", destination.display()))?;
        file.write_all(contents)
            .map_err(|error| format!("写入暂存文件 {} 失败：{error}", destination.display()))?;
    }

    let had_previous = match fs::symlink_metadata(target) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(format!("拒绝替换符号链接目标：{}", target.display()).into());
        }
        Ok(metadata) if metadata.is_dir() => true,
        Ok(_) => return Err(format!("目标存在但不是目录：{}", target.display()).into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(format!("读取目标目录 {} 失败：{error}", target.display()).into()),
    };

    let backup = unique_backup(parent, label)?;
    if had_previous {
        rename(target, &backup)
            .map_err(|error| format!("备份旧目录 {} 失败：{error}", target.display()))?;
    }
    if let Err(error) = rename(staging.path(), target) {
        if had_previous && let Err(restore_error) = rename(&backup, target) {
            return Err(format!(
                "发布目录 {} 失败：{error}；恢复旧目录也失败：{restore_error}；旧目录已保全在 {}",
                target.display(),
                backup.display()
            )
            .into());
        }
        return Err(format!("发布目录 {} 失败：{error}", target.display()).into());
    }

    if had_previous && let Err(error) = fs::remove_dir_all(&backup) {
        eprintln!("清理已替换的目录备份 {} 失败：{error}", backup.display());
    }
    Ok(())
}

fn unique_backup(parent: &Path, label: &str) -> crate::Result<PathBuf> {
    loop {
        let id = NEXT_BACKUP_ID.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{label}.backup.{}.{id}", std::process::id()));
        match fs::symlink_metadata(&candidate) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(candidate),
            Ok(_) => continue,
            Err(error) => return Err(error.into()),
        }
    }
}

#[cfg(all(test, not(miri)))]
mod tests;
