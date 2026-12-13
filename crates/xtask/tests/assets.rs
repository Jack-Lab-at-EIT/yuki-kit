//! 版本查询供每周诊断读入 CMake，标准输出只能包含锁定版本。
#![cfg(feature = "qt")]

use std::process::Command;

#[test]
fn qt_version_is_a_standalone_query() -> std::io::Result<()> {
    let query = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        command.args(["assets", "qt", "--version"]);
        command
    };
    let version = query().output()?;
    assert!(version.status.success(), "{version:?}");
    assert_eq!(
        version.stdout,
        format!("{}\n", yuki_xtask::assets::qt::VERSION).as_bytes()
    );

    let invalid = query().args(["--extractor", "unused"]).output()?;
    assert!(!invalid.status.success());
    assert!(invalid.stdout.is_empty());
    Ok(())
}
