//! Panta Qt 6.12.1 官方预编译资产。
//!
//! 清单与 Panta `native/cmake/qt-provision.cmake` 保持一致：使用 Qt 官方
//! qtsdkrepository 的平台归档和 SHA-256；Qt 模块解到同一 SDK 根目录，Linux
//! ICU 单独解到 `lib/`，供 Qt 工具按 `$ORIGIN/../lib` 加载。安装仅在调用方
//! 显式调用 [`install`] 时发生。

use std::path::{Path, PathBuf};

use crate::Result;
use crate::assets::{Archive, ArchiveKind, Target, install_profile};
use crate::paths::Project;

/// 固定的 Qt 版本。
pub const VERSION: &str = "6.12.1";

#[cfg(test)]
const OFFICIAL_REPOSITORY: &str = "https://download.qt.io/online/qtsdkrepository";

const MACOS_ARM64_ARCHIVES: &[Archive<'static>] = &[
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/mac_x64/desktop/qt6_6121/qt6_6121/qt.qt6.6121.clang_64/6.12.1-0-202611180803qtbase-MacOS-MacOS_26-Clang-MacOS-MacOS_26-X86_64-ARM64.7z",
        sha256: "e62976c77ce878b1aa04eac204a5e77eafe08cba7aae7fbf545f00b7df12978c",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/mac_x64/desktop/qt6_6121/qt6_6121/qt.qt6.6121.clang_64/6.12.1-0-202611180803qtdeclarative-MacOS-MacOS_26-Clang-MacOS-MacOS_26-X86_64-ARM64.7z",
        sha256: "08f53c1a370e2f86f9bc5f7c6b4987b385069f1573fc20555208b54040415106",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/mac_x64/desktop/qt6_6121/qt6_6121/qt.qt6.6121.clang_64/6.12.1-0-202611180803qttools-MacOS-MacOS_26-Clang-MacOS-MacOS_26-X86_64-ARM64.7z",
        sha256: "779177796274ab02f296dfed1b79bb1cb78ef6e678ba156c04b6bf48673f4bec",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/mac_x64/desktop/qt6_6121/qt6_6121/qt.qt6.6121.clang_64/6.12.1-0-202611180803qtsvg-MacOS-MacOS_26-Clang-MacOS-MacOS_26-X86_64-ARM64.7z",
        sha256: "ea786535052c13deea2a54124572df363a5c29d4de0908995f13ce2130df3860",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/mac_x64/desktop/qt6_6121/qt6_6121/qt.qt6.6121.addons.qtscxml.clang_64/6.12.1-0-202611180803qtscxml-MacOS-MacOS_26-Clang-MacOS-MacOS_26-X86_64-ARM64.7z",
        sha256: "605cb4c7d32ead56bd5c7c40c71febb3901ef605dce4dc7aac385f51fa86effe",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
];

const LINUX_X64_ARCHIVES: &[Archive<'static>] = &[
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/linux_x64/desktop/qt6_6121/qt6_6121/qt.qt6.6121.linux_gcc_64/6.12.1-0-202611180427qtbase-Linux-RHEL_9_6-GCC-Linux-RHEL_9_6-X86_64.7z",
        sha256: "4d788ab11c38af56f0d6fead23cf6e133e5fb9c8c31ffe41bfc1df2a21c1dc39",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/linux_x64/desktop/qt6_6121/qt6_6121/qt.qt6.6121.linux_gcc_64/6.12.1-0-202611180427qtdeclarative-Linux-RHEL_9_6-GCC-Linux-RHEL_9_6-X86_64.7z",
        sha256: "f1099a9debf5c610ea4d59504dda85b62536febc62e68f47e47cb65c870f08d5",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/linux_x64/desktop/qt6_6121/qt6_6121/qt.qt6.6121.linux_gcc_64/6.12.1-0-202611180427qttools-Linux-RHEL_9_6-GCC-Linux-RHEL_9_6-X86_64.7z",
        sha256: "a1933d2e769cb6492fb175f12bbf4541b7adcd205366108e1d1c37614c58bd98",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/linux_x64/desktop/qt6_6121/qt6_6121/qt.qt6.6121.linux_gcc_64/6.12.1-0-202611180427qtsvg-Linux-RHEL_9_6-GCC-Linux-RHEL_9_6-X86_64.7z",
        sha256: "7f1be015cf4adb403e671410931605da3ec4d446cd18407fdac16199dab2e75e",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/linux_x64/desktop/qt6_6121/qt6_6121/qt.qt6.6121.addons.qtscxml.linux_gcc_64/6.12.1-0-202611180427qtscxml-Linux-RHEL_9_6-GCC-Linux-RHEL_9_6-X86_64.7z",
        sha256: "89fa5f12f6a4c85ab26597de0c9bc768cd71ee5ff3c8eaa89cef72ade45c0e72",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/linux_x64/desktop/qt6_6121/qt6_6121/qt.qt6.6121.linux_gcc_64/6.12.1-0-202611180427icu-linux-Rhel8.6-x86_64.7z",
        sha256: "5e2f2e0016e4c3264a2eb38073e65f4a39b7aea8d48424e205551b3ac44c5937",
        destination: "lib",
        kind: ArchiveKind::SevenZip,
    },
];

const WINDOWS_X64_ARCHIVES: &[Archive<'static>] = &[
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/windows_x86/desktop/qt6_6121/qt6_6121_msvc2022_64/qt.qt6.6121.win64_msvc2022_64/6.12.1-0-202611180427qtbase-Windows-Windows_11_24H2-MSVC2022-Windows-Windows_11_24H2-X86_64.7z",
        sha256: "7e96dac9569f350c4e328be9f4a53ed18175ebfeec3e997cdd16832582ceb71e",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/windows_x86/desktop/qt6_6121/qt6_6121_msvc2022_64/qt.qt6.6121.win64_msvc2022_64/6.12.1-0-202611180427qtdeclarative-Windows-Windows_11_24H2-MSVC2022-Windows-Windows_11_24H2-X86_64.7z",
        sha256: "00e0c3b59893fdb19379a50d695a795ba0264c5038c99b6f291f5b42752ebbe1",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/windows_x86/desktop/qt6_6121/qt6_6121_msvc2022_64/qt.qt6.6121.win64_msvc2022_64/6.12.1-0-202611180427qttools-Windows-Windows_11_24H2-MSVC2022-Windows-Windows_11_24H2-X86_64.7z",
        sha256: "38870d9905d612d6801d2b2e0d2a1e48dc84a641f0674ee7106df3a80f820215",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/windows_x86/desktop/qt6_6121/qt6_6121_msvc2022_64/qt.qt6.6121.win64_msvc2022_64/6.12.1-0-202611180427qtsvg-Windows-Windows_11_24H2-MSVC2022-Windows-Windows_11_24H2-X86_64.7z",
        sha256: "a45551f4e5876ad1b2cd8d969967f78f5040f3c31cf9991892a3da130b8ee739",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
    Archive {
        url: "https://download.qt.io/online/qtsdkrepository/windows_x86/desktop/qt6_6121/qt6_6121_msvc2022_64/qt.qt6.6121.addons.qtscxml.win64_msvc2022_64/6.12.1-0-202611180427qtscxml-Windows-Windows_11_24H2-MSVC2022-Windows-Windows_11_24H2-X86_64.7z",
        sha256: "93c102ff7db0dc0191a0e2f2a9d91d170bf041e021bad522c426f18119a0534f",
        destination: "",
        kind: ArchiveKind::SevenZip,
    },
];

/// 返回指定平台的 Qt 模块与运行时归档清单。
pub const fn archives(target: Target) -> &'static [Archive<'static>] {
    match target {
        Target::MacosArm64 => MACOS_ARM64_ARCHIVES,
        Target::LinuxX64 => LINUX_X64_ARCHIVES,
        Target::WindowsX64 => WINDOWS_X64_ARCHIVES,
    }
}

/// 安装宿主平台的 Qt SDK，返回已校验的缓存目录。
///
/// `extractor` 由调用方提供；传 `None` 时公共安装器使用 CMake 自带的解包能力。
///
/// # Errors
/// 宿主平台不受支持、归档下载或 SHA-256 校验失败、解包失败，或安装目录缺少
/// 所选组件的代表文件时返回错误。
pub fn install(project: &Project, extractor: Option<&Path>) -> Result<PathBuf> {
    let target = Target::host()?;
    install_profile(
        project,
        "qt",
        VERSION,
        target,
        archives(target),
        extractor,
        |root| complete(root, target),
    )
}

const CONFIGS: &[&str] = &[
    "lib/cmake/Qt6/Qt6Config.cmake",
    "lib/cmake/Qt6Core/Qt6CoreConfig.cmake",
    "lib/cmake/Qt6Qml/Qt6QmlConfig.cmake",
    "lib/cmake/Qt6Quick/Qt6QuickConfig.cmake",
    "lib/cmake/Qt6Svg/Qt6SvgConfig.cmake",
    "lib/cmake/Qt6StateMachine/Qt6StateMachineConfig.cmake",
];

fn complete(root: &Path, target: Target) -> bool {
    let tools = if target == Target::WindowsX64 {
        ["bin/qmlformat.exe", "bin/lrelease.exe"]
    } else {
        ["bin/qmlformat", "bin/lrelease"]
    };
    CONFIGS
        .iter()
        .copied()
        .chain(tools)
        .all(|file| root.join(file).is_file())
        && (target != Target::LinuxX64 || root.join("lib/libicui18n.so.73").is_file())
}

#[cfg(test)]
mod tests {
    use super::{OFFICIAL_REPOSITORY, VERSION, archives};
    use crate::assets::{ArchiveKind, Target};

    #[test]
    fn each_platform_has_the_expected_modules_and_pinned_digests() {
        assert_eq!(VERSION, "6.12.1");
        assert_eq!(
            OFFICIAL_REPOSITORY,
            "https://download.qt.io/online/qtsdkrepository"
        );

        for (target, expected_components) in [
            (
                Target::MacosArm64,
                ["qtbase", "qtdeclarative", "qttools", "qtsvg", "qtscxml"].as_slice(),
            ),
            (
                Target::LinuxX64,
                [
                    "qtbase",
                    "qtdeclarative",
                    "qttools",
                    "qtsvg",
                    "qtscxml",
                    "icu",
                ]
                .as_slice(),
            ),
            (
                Target::WindowsX64,
                ["qtbase", "qtdeclarative", "qttools", "qtsvg", "qtscxml"].as_slice(),
            ),
        ] {
            let entries = archives(target);
            let components = entries
                .iter()
                .map(|archive| {
                    assert!(archive.url.starts_with(OFFICIAL_REPOSITORY));
                    assert_eq!(archive.sha256.len(), 64);
                    assert!(archive.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()));
                    assert_eq!(archive.kind, ArchiveKind::SevenZip);
                    let filename = archive
                        .url
                        .rsplit('/')
                        .next()
                        .unwrap_or_else(|| panic!("归档缺少文件名：{}", archive.url));
                    [
                        "qtbase",
                        "qtdeclarative",
                        "qttools",
                        "qtsvg",
                        "qtscxml",
                        "icu",
                    ]
                    .into_iter()
                    .find(|component| filename.contains(component))
                    .unwrap_or_else(|| panic!("未知的 Qt 组件：{filename}"))
                })
                .collect::<Vec<_>>();
            assert_eq!(components, expected_components);
        }
    }

    #[test]
    fn only_linux_icu_is_extracted_into_the_library_directory() {
        assert!(
            archives(Target::LinuxX64)
                .iter()
                .any(|archive| archive.url.contains("icu-linux") && archive.destination == "lib")
        );
        for target in [Target::MacosArm64, Target::WindowsX64] {
            assert!(
                archives(target)
                    .iter()
                    .all(|archive| archive.destination.is_empty())
            );
        }
    }
}

#[cfg(all(test, not(miri)))]
#[test]
fn incomplete_selected_components_invalidate_the_sdk() -> Result {
    use std::fs;
    let fixture = crate::tools::Staging::create(&std::env::temp_dir(), "qt-fixture")?;
    let root = fixture.path();
    for file in
        CONFIGS
            .iter()
            .copied()
            .chain(["bin/qmlformat", "bin/lrelease", "lib/libicui18n.so.73"])
    {
        let path = root.join(file);
        fs::create_dir_all(path.parent().ok_or("夹具路径缺少父目录")?)?;
        fs::write(&path, "fixture")?;
    }
    assert!(complete(root, Target::LinuxX64));
    for missing in [
        "lib/cmake/Qt6Svg/Qt6SvgConfig.cmake",
        "bin/lrelease",
        "lib/libicui18n.so.73",
    ] {
        fs::remove_file(root.join(missing))?;
        assert!(!complete(root, Target::LinuxX64), "{missing}");
        fs::write(root.join(missing), "fixture")?;
    }
    Ok(())
}
