//! 通过真实 CLI 检查选择计划，并在隔离的 PATH 中记录 Cargo 参数和失败传播。

use std::collections::BTreeSet;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::process::{Command, Stdio};

use yuki_platform::{host::executable_name, staging::Staging};
use yuki_xtask::Result;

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
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["provision", "--miri", "--cache-info"])
        .output()?;
    assert!(output.status.success(), "{output:?}");
    let info = String::from_utf8(output.stdout)?;
    let mut lines = info.lines();
    let key = lines
        .next()
        .and_then(|s| s.strip_prefix("key="))
        .ok_or("缺少缓存键")?;
    let path = lines
        .next()
        .and_then(|s| s.strip_prefix("path="))
        .ok_or("缺少缓存目录")?;
    assert!(!key.is_empty() && lines.next().is_none());
    assert_eq!(
        std::path::Path::new(path),
        std::path::Path::new(".toolchain/miri/rustup")
    );
    check_plans()?;
    check_commit_range()?;
    check_dispatch()
}

fn check_plans() -> Result {
    const ALL_MIRI: &str = "miri_packages=cae-doe cae-fit cae-material cae-mesh cae-post";
    for package in ["cae-doe", "cae-fit", "cae-material", "cae-mesh", "cae-post"] {
        check_plan(
            &[],
            &format!("crates/{package}/src/lib.rs\n"),
            &[
                "changed_files=1",
                &format!("packages_l1=[\"{package}\"]"),
                r#"packages_l2=["cae-bench"]"#,
                "rust=true",
                "miri=true",
                &format!("miri_packages={package}"),
            ],
        )?;
    }
    for (args, input, expected) in [
        (
            &[][..],
            "crates/xtask/src/main.rs\n",
            &[
                "packages_l1=[\"xtask\"]",
                "packages_l2=[]",
                "rust=true",
                "miri=false",
                "miri_packages=",
            ][..],
        ),
        (
            &[],
            "crates/cae-bench/src/main.rs\n",
            &[
                r#"packages_l1=["cae-bench"]"#,
                "packages_l2=[]",
                "rust=true",
                "miri=false",
                "miri_packages=",
            ],
        ),
        (
            &[],
            "crates/cae-post/src/lib.rs\ncrates/xtask/src/main.rs\ncrates/cae-fit/src/lib.rs\ncrates/cae-fit/src/qr.rs\n",
            &[
                "packages_l1=[\"cae-fit\",\"cae-post\",\"xtask\"]",
                r#"packages_l2=["cae-bench"]"#,
                "rust=true",
                "miri=true",
                "miri_packages=cae-fit cae-post",
            ],
        ),
        (
            &[],
            "README.md\nLICENSE\n",
            &[
                "docs_only=true",
                "packages=[]",
                "rust=false",
                "miri=false",
                "miri_packages=",
            ],
        ),
        (
            &[],
            "Cargo.toml\n",
            &["full_scope=true", "rust=true", "miri=true", ALL_MIRI],
        ),
        (
            &[],
            "",
            &[
                "changed_files=0",
                "full_scope=true",
                "packages_l1=[]",
                "rust=true",
                "miri=true",
                ALL_MIRI,
            ],
        ),
        (
            &["--force-full"],
            "",
            &[
                "full_scope=true",
                "packages_l1=[]",
                "packages_l2=[\"cae-bench\",\"cae-doe\",\"cae-fit\",\"cae-material\",\"cae-mesh\",\"cae-post\",\"xtask\"]",
                "rust=true",
                "miri=true",
                ALL_MIRI,
            ],
        ),
    ] {
        check_plan(args, input, expected)?;
    }
    Ok(())
}

fn check_plan(args: &[&str], input: &str, expected: &[&str]) -> Result {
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
    let mut keys = BTreeSet::new();
    for line in stdout.lines() {
        let (key, _) = line.split_once('=').ok_or("CI 输出缺少等号")?;
        assert!(keys.insert(key), "重复的 CI 输出 {key}: {stdout}");
    }
    for line in expected {
        assert!(
            stdout.lines().any(|actual| actual == *line),
            "{line}: {stdout}"
        );
    }
    Ok(())
}

// 独立 Git 仓库提供提交树，Cargo 元数据仍来自真实工作区。
fn check_commit_range() -> Result {
    let dir = Staging::create(&env::temp_dir(), "yuki-range")?;
    // Git hook 可能导出调用仓库的索引和对象目录，夹具只能读写临时仓库。
    let isolated = |program: &str| {
        let mut command = Command::new(program);
        for (key, _) in env::vars_os() {
            if key.as_encoded_bytes().starts_with(b"GIT_") {
                command.env_remove(key);
            }
        }
        command
            .env("GIT_DIR", dir.path().join(".git"))
            .env("GIT_WORK_TREE", dir.path());
        command
    };
    let git = |args: &[&str]| -> Result {
        let output = isolated("git")
            .current_dir(dir.path())
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.org",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=.disabled-hooks",
            ])
            .args(args)
            .output()?;
        assert!(output.status.success(), "{args:?}: {output:?}");
        Ok(())
    };
    git(&["init"])?;
    git(&["commit", "--allow-empty", "-m", "base"])?;
    fs::write(dir.path().join("README.md"), "docs")?;
    git(&["add", "README.md"])?;
    git(&["commit", "-m", "docs"])?;
    fs::write(dir.path().join("Cargo.toml"), "pending")?;
    git(&["add", "Cargo.toml"])?;

    let plan = |base: &str| {
        isolated(env!("CARGO_BIN_EXE_xtask"))
            .args(["test-plan", "--ci", "--base", base])
            .output()
    };
    for (base, expected) in [
        ("HEAD~1", ["changed_files=1", "docs_only=true"]),
        ("HEAD", ["changed_files=0", "full_scope=true"]),
    ] {
        let output = plan(base)?;
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout)?;
        for line in expected {
            assert!(stdout.lines().any(|actual| actual == line), "{stdout}");
        }
    }
    assert!(!plan("missing-ref")?.status.success());
    Ok(())
}

fn check_dispatch() -> Result {
    let dir = Staging::create(&env::temp_dir(), "yuki-cli")?;
    let trace = dir.path().join("trace");
    fs::write(&trace, "")?;
    fs::copy(
        env::current_exe()?,
        dir.path().join(executable_name("cargo")),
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
        &["ub-check", "xtask"],
        &["ub-check", "*"],
        &["ub-check", "cae-doe", "unknown"],
        &["ub-check", ""],
        &["test-rust"],
        &["test-rust", "--workspace", "xtask"],
        &["test-rust", "xtask", "unknown"],
        &["test-rust", ""],
        &["test-rust", "yuki-agent-core"],
        &["test-rust", "yuki-agent-providers"],
        &["test-rust", "yuki-platform"],
        &["test-rust", "yuki-xtask"],
        &["lint", "clippy", "--package", "yuki-platform", "--check"],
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
        "lint clippy --package xtask --check",
        "lint clippy --package cae-mesh --check",
        "test-rust cae-mesh xtask",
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
            "clippy --locked -p xtask --all-targets -- -D warnings\n",
            "clippy --locked -p xtask --all-features --all-targets -- -D warnings\n",
            "clippy --locked -p cae-mesh --all-targets -- -D warnings\n",
            "check --locked --benches -p cae-mesh -p xtask\n",
            "test --locked -p cae-mesh -p xtask\n",
            "test --locked -p xtask --all-features\n",
            "check --locked --benches --workspace\n",
            "test --locked --workspace\n",
            "test --locked -p xtask --all-features\n",
            "check --locked --benches -p xtask\n",
        )
    );
    Ok(())
}
