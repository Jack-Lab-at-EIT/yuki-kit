//! 通过真实 CLI 检查选择计划，并在隔离的 PATH 中记录 Cargo 参数和失败传播。

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::process::{Command, Stdio};

use yuki_xtask::{Result, tools::Staging};

fn main() -> Result {
    if let Some(path) = env::var_os("YUKI_CLI_TRACE") {
        let args = env::args().skip(1).collect::<Vec<_>>();
        writeln!(
            OpenOptions::new().append(true).open(path)?,
            "{}",
            args.join(" ")
        )?;
        if env::var_os("YUKI_FAIL_CHECK").is_some() && args[0] == "check" {
            std::process::exit(37);
        }
        return Ok(());
    }
    check_plans()?;
    check_dispatch()
}

fn check_plans() -> Result {
    for (args, input, expected) in [
        (
            &[][..],
            "crates/yuki-platform/src/platform.rs\n",
            &[
                "changed_files=1",
                "packages_l1=[\"yuki-platform\"]",
                "packages_l2=[\"xtask\",\"yuki-xtask\"]",
                "miri=true",
            ][..],
        ),
        (
            &[],
            "crates/yuki-agent-core/src/lib.rs\n",
            &[
                "packages_l1=[\"yuki-agent-core\"]",
                "packages_l2=[\"yuki-agent-responses\"]",
                "miri=true",
            ],
        ),
        (
            &[],
            "crates/yuki-agent-responses/src/lib.rs\n",
            &[
                "packages_l1=[\"yuki-agent-responses\"]",
                "packages_l2=[]",
                "miri=true",
            ],
        ),
        (
            &[],
            "README.md\nLICENSE\n",
            &["docs_only=true", "packages=[]", "miri=false"],
        ),
        (
            &[],
            "",
            &[
                "changed_files=0",
                "full_scope=true",
                "packages_l1=[]",
                "miri=true",
            ],
        ),
        (
            &["--force-full"],
            "",
            &[
                "full_scope=true",
                "packages_l1=[]",
                "packages_l2=[\"cae-mesh\",\"xtask\",\"yuki-agent-core\",\"yuki-agent-responses\",\"yuki-platform\",\"yuki-xtask\"]",
                "miri=true",
            ],
        ),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(["test-plan", "--ci"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or("未连接标准输入")?
            .write_all(input.as_bytes())?;
        let output = child.wait_with_output()?;
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout)?;
        for line in expected {
            assert!(
                stdout.lines().any(|actual| actual == *line),
                "{line}: {stdout}"
            );
        }
    }
    Ok(())
}

fn check_dispatch() -> Result {
    let dir = Staging::create(&env::temp_dir(), "yuki-cli")?;
    let trace = dir.path().join("trace");
    fs::write(&trace, "")?;
    fs::copy(
        env::current_exe()?,
        dir.path().join(format!("cargo{}", env::consts::EXE_SUFFIX)),
    )?;
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_xtask"));
        cmd.env("YUKI_CLI_TRACE", &trace).env("PATH", dir.path());
        cmd
    };
    for args in [
        &["test-plan", "--force-full"][..],
        &["test-plan", "--ci", "--base"],
        &["test-plan", "--ci", "--base", "--force-full"],
        &["test-plan", "--ci", "--unknown"],
        &["test-rust"],
        &["test-rust", "--workspace", "xtask"],
        &["test-rust", "xtask", "unknown"],
        &["test-rust", ""],
        &["lint", "clippy", "--package", "xtask"],
        &["lint", "clippy", "--package", "*", "--check"],
    ] {
        let output = cli().args(args).output()?;
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("未知"),
            "{args:?}: {output:?}"
        );
    }
    assert_eq!(fs::read_to_string(&trace)?, "");
    for args in [
        "lint clippy --package yuki-platform --check",
        "lint clippy --package cae-mesh --check",
        "test-rust cae-mesh yuki-xtask",
        "test-rust --workspace",
    ] {
        let output = cli().args(args.split_whitespace()).output()?;
        assert!(output.status.success(), "{args}: {output:?}");
    }
    let failed = cli()
        .env("YUKI_FAIL_CHECK", "1")
        .args(["test-rust", "xtask"])
        .output()?;
    assert_eq!(failed.status.code(), Some(37), "{failed:?}");
    assert_eq!(
        fs::read_to_string(trace)?,
        concat!(
            "clippy --locked -p yuki-platform --all-targets -- -D warnings\n",
            "clippy --locked -p yuki-platform --all-features --all-targets -- -D warnings\n",
            "clippy --locked -p cae-mesh --all-targets -- -D warnings\n",
            "check --locked --benches -p cae-mesh -p yuki-xtask\n",
            "test --locked -p cae-mesh -p yuki-xtask\n",
            "test --locked -p yuki-xtask --all-features\n",
            "check --locked --benches --workspace\n",
            "test --locked --workspace\n",
            "test --locked -p yuki-platform --all-features\n",
            "test --locked -p yuki-xtask --all-features\n",
            "test --locked -p xtask --all-features\n",
            "check --locked --benches -p xtask\n",
        )
    );
    Ok(())
}
