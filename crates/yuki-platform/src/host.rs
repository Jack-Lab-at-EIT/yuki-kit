//! 当前 Rust 编译单元的宿主平台信息与可执行文件命名规则。

use std::path::Path;

/// Rust 编译单元当前运行的宿主操作系统。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostOs {
    /// Microsoft Windows。
    Windows,
    /// Apple macOS。
    Macos,
    /// Linux。
    Linux,
    /// 其他操作系统。
    Other,
}

/// 当前编译单元的宿主操作系统。
pub const HOST_OS: HostOs = if cfg!(windows) {
    HostOs::Windows
} else if cfg!(target_os = "macos") {
    HostOs::Macos
} else if cfg!(target_os = "linux") {
    HostOs::Linux
} else {
    HostOs::Other
};

/// 当前编译单元的 Rust 宿主架构名称。
pub const HOST_ARCH: &str = std::env::consts::ARCH;

/// 当前编译单元的 Rust 宿主操作系统名称。
pub const HOST_OS_NAME: &str = std::env::consts::OS;

/// 当前编译单元是否使用 MSVC ABI。
pub const HOST_USES_MSVC_ABI: bool = cfg!(target_env = "msvc");

/// 返回当前宿主平台上的可执行文件名。
pub fn executable_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// 判断路径是否具有当前宿主平台要求的可执行文件扩展名。
pub fn executable_extension_matches(path: &Path) -> bool {
    if HOST_OS == HostOs::Windows {
        path.extension()
            .is_some_and(|extension| std::ffi::OsStr::new("exe").eq_ignore_ascii_case(extension))
    } else {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_names_use_the_host_suffix() {
        assert_eq!(
            executable_name("solver"),
            format!("solver{}", std::env::consts::EXE_SUFFIX)
        );
    }

    #[test]
    fn host_constants_match_rust_target_constants() {
        assert_eq!(HOST_ARCH, std::env::consts::ARCH);
        assert_eq!(HOST_OS_NAME, std::env::consts::OS);
        assert_eq!(HOST_USES_MSVC_ABI, cfg!(target_env = "msvc"));
        assert_eq!(
            HOST_OS,
            match HOST_OS_NAME {
                "windows" => HostOs::Windows,
                "macos" => HostOs::Macos,
                "linux" => HostOs::Linux,
                _ => HostOs::Other,
            }
        );
    }

    #[test]
    fn executable_extension_policy_matches_host() {
        if HOST_OS == HostOs::Windows {
            assert!(executable_extension_matches(Path::new("solver.EXE")));
            assert!(!executable_extension_matches(Path::new("solver")));
        } else {
            assert!(executable_extension_matches(Path::new("solver")));
        }
    }
}
