//! 完整文件集合的目录发布。

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use crate::tools::{self, Staging};
use yuki_platform::is_windows_device_name;

/// 将命名文件集合发布为一个目录。
///
/// 调用期间父目录及祖先必须保持稳定，不能同时发布嵌套目录。
/// 同一父目录内通过此函数发布的写者共用进程间锁。文件先完整写入同一父目录下的暂存目录，随后通过两次目录重命名切换；
/// 因此切换期间目标路径可能短暂不存在，并不承诺无间隙原子替换。切换失败时会尝试恢复旧目录。若恢复也失败，旧目录备份会保留，
/// 错误中包含备份路径。发布成功后若备份清理失败，会保留备份并输出诊断，函数仍返回成功，因为新目录已经生效。
///
/// 所有写者须使用本协议，独占管理可信的 `.yuki-xtask-locks` 目录。进程中断后，
/// 下次发布相同目标会先复核事务、恢复旧树或清理已提交备份。无法判定时保留现场并报错。
/// 不保证断电持久性。旧版散落的备份不参与自动恢复。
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

    let locks = parent.join(".yuki-xtask-locks");
    ordinary_directory(&locks)?;
    let _lock = tools::install_lock_in(&locks, "directory-publish")?;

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
    let locks = parent.join(".yuki-xtask-locks");
    let transactions = locks.join("directory-v1");
    ordinary_directory(&transactions)?;
    fs::create_dir_all(&transactions)?;
    let transaction = transactions.join(label);
    recover(target, &transaction, rename)
        .map_err(|error| format!("恢复事务 {} 失败：{error}", transaction.display()))?;
    let had_previous = ordinary_directory(target)?;

    // 先完整准备事务再登记。登记前中断最多留下不包含旧树的临时目录。
    let pending = Staging::create(&locks, "publish")?;
    let candidate = pending.path().join("new.staging.tree");
    fs::create_dir(&candidate)?;
    for (name, contents) in files {
        let destination = candidate.join(name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destination)
            .map_err(|error| format!("创建暂存文件 {} 失败：{error}", destination.display()))?;
        file.write_all(contents)
            .map_err(|error| format!("写入暂存文件 {} 失败：{error}", destination.display()))?;
    }
    if !had_previous {
        return rename(&candidate, target)
            .map_err(|error| format!("发布目录 {} 失败：{error}", target.display()).into());
    }

    let owner = Owner {
        name: label.to_owned(),
        old: identity(target)?,
        new: identity(&candidate)?,
    };
    fs::write(pending.path().join("owner"), serde_json::to_vec(&owner)?)?;
    fs::rename(pending.path(), &transaction)?;
    let backup = transaction.join("old");
    let staged = transaction.join("new.staging.tree");
    if let Err(error) = rename(target, &backup) {
        cleanup(&transaction);
        return Err(format!("备份旧目录 {} 失败：{error}", target.display()).into());
    }
    if let Err(error) = rename(&staged, target) {
        if let Err(restore_error) = rename(&backup, target) {
            return Err(format!(
                "发布目录 {} 失败：{error}；恢复旧目录也失败：{restore_error}；旧目录已保全在 {}",
                target.display(),
                backup.display()
            )
            .into());
        }
        cleanup(&transaction);
        return Err(format!("发布目录 {} 失败：{error}", target.display()).into());
    }
    cleanup(&transaction);
    Ok(())
}

fn ordinary_directory(path: &Path) -> crate::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !is_redirect(&metadata) => Ok(true),
        Ok(_) => Err(format!("拒绝链接或非普通目录：{}", path.display()).into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!("读取目录 {} 失败：{error}", path.display()).into()),
    }
}

#[cfg(windows)]
fn is_redirect(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
}

#[cfg(not(windows))]
fn is_redirect(metadata: &fs::Metadata) -> bool {
    metadata.is_symlink()
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Owner {
    name: String,
    old: (u64, u64),
    new: (u64, u64),
}

// 身份用于拒绝意外替换，不能替代对写者和事务目录的信任。
fn identity(path: &Path) -> std::io::Result<(u64, u64)> {
    let metadata = fs::symlink_metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok((metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        Ok((0, metadata.creation_time()))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = metadata;
        Ok((0, 0))
    }
}

fn recover(
    target: &Path,
    transaction: &Path,
    rename: &mut impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> crate::Result {
    if !ordinary_directory(transaction)? {
        return Ok(());
    }
    let owner = transaction.join("owner");
    let backup = transaction.join("old");
    let staged = transaction.join("new.staging.tree");
    let mut entries = fs::read_dir(transaction)?.peekable();
    if entries.peek().is_none() {
        // 清理在删除 owner 后中断，专用命名空间内只剩空壳。
        return Ok(fs::remove_dir(transaction)?);
    }
    for entry in entries {
        let path = entry?.path();
        if path != owner && path != backup && path != staged {
            return Err(format!("未知事务文件 {}", path.display()).into());
        }
    }
    let metadata = fs::symlink_metadata(&owner)?;
    if !metadata.is_file() || is_redirect(&metadata) {
        return Err("拒绝非普通事务标记".into());
    }
    let owner: Owner = serde_json::from_slice(&fs::read(&owner)?)?;
    let has_backup = ordinary_directory(&backup)?;
    let has_staged = ordinary_directory(&staged)?;
    if target.file_name() != Some(std::ffi::OsStr::new(&owner.name))
        || (has_backup && identity(&backup)? != owner.old)
        || (has_staged && identity(&staged)? != owner.new)
    {
        return Err("事务归属不明".into());
    }

    // 只有第二次 rename 才会消耗暂存树。清理时先删旧树，避免将半删的备份恢复为目标。
    match (ordinary_directory(target)?, has_backup, has_staged) {
        (false, true, true) => rename(&backup, target)
            .map_err(|error| format!("恢复旧目录 {} 失败：{error}", backup.display()))?,
        (true, true, false) if identity(target)? == owner.new => {}
        (true, false, _) if identity(target)? == owner.old => {}
        (true, false, false) if identity(target)? == owner.new => {}
        _ => return Err(format!("目标与备份状态不明，保留 {}", backup.display()).into()),
    }
    remove_transaction(transaction)
}

fn remove_transaction(transaction: &Path) -> crate::Result {
    for name in ["old", "new.staging.tree"] {
        let path = transaction.join(name);
        if ordinary_directory(&path)? {
            fs::remove_dir_all(path)?;
        }
    }
    fs::remove_file(transaction.join("owner"))?;
    fs::remove_dir(transaction)?;
    Ok(())
}

fn cleanup(transaction: &Path) {
    if let Err(error) = remove_transaction(transaction) {
        eprintln!("清理目录事务 {} 失败：{error}", transaction.display());
    }
}

#[cfg(all(test, not(miri)))]
mod tests;
