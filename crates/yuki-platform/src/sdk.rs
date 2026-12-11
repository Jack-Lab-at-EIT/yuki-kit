//! 实际平台 SDK 的发现入口。

use std::ffi::OsString;
use std::path::PathBuf;

/// 查找 MSVC Build Tools 环境变量，供 Ninja 的 SDK 与 CRT 定位使用。
pub fn msvc_environment(target: &str) -> Result<Vec<(OsString, OsString)>, String> {
    if !target.contains("windows-msvc") {
        return Ok(Vec::new());
    }

    #[cfg(windows)]
    {
        cc::windows_registry::find_tool(target, "cl.exe")
            .map(|tool| {
                tool.to_command()
                    .get_envs()
                    .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())))
                    .collect()
            })
            .ok_or_else(|| {
                "未找到 MSVC Build Tools / Windows SDK；请安装平台 SDK 后重试".to_owned()
            })
    }
    #[cfg(not(windows))]
    {
        Err("未找到 MSVC Build Tools / Windows SDK；请安装平台 SDK 后重试".to_owned())
    }
}

/// 通过 `xcrun` 定位 Apple macOS SDK，失败时保留其诊断信息。
pub fn macos_sdk_path() -> Result<Option<PathBuf>, String> {
    if !cfg!(target_os = "macos") {
        return Ok(None);
    }
    let output = std::process::Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .map_err(|error| format!("无法定位 Apple SDK：{error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    if !path.is_dir() {
        return Err(format!("Apple SDK 不存在：{}", path.display()));
    }
    Ok(Some(path))
}
