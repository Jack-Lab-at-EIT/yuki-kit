//! 用同一个 Rust 可执行文件模拟 rustup、Cargo 和覆盖率工具，隔离 PATH 和缓存。

use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::json;
use yuki_platform::host::executable_name;
use yuki_xtask::{Result, diagnostics, paths::Project, tools::Staging};

fn main() -> Result {
    let exe = env::current_exe()?;
    if env::var_os("YUKI_DIAGNOSTIC_CHILD").is_some() {
        let args = env::args().skip(1).collect::<Vec<_>>();
        return match exe.file_stem().and_then(|name| name.to_str()) {
            Some("rustup") | Some("cargo") | Some("cargo-llvm-cov") => tool(&args),
            _ => check_coverage(),
        };
    }

    let temp = Staging::create(&env::temp_dir(), "yuki-diagnostics")?;
    for name in ["rustup", "cargo"] {
        fs::copy(&exe, temp.path().join(executable_name(name)))?;
    }
    let output = Command::new(exe)
        .current_dir(temp.path())
        .env("YUKI_DIAGNOSTIC_CHILD", "1")
        .env("PATH", temp.path())
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert!(
        temp.path()
            .join("target/rust-coverage/summary.txt")
            .is_file()
    );
    Ok(())
}

fn check_coverage() -> Result {
    let project = Project::from_root(env::current_dir()?)?;
    diagnostics::coverage(&project, 85.0)?;
    let path = "target/rust-coverage/summary.txt";
    let summary = fs::read_to_string(path)?;
    assert!(
        summary.split_whitespace().any(|word| word == "9/10"),
        "{summary}"
    );
    assert!(summary.contains("含内联测试"), "{summary}");

    fs::write("invalid-metrics", "1")?;
    let error = diagnostics::coverage(&project, 85.0)
        .err()
        .ok_or("应拒绝缺少行数的报告")?;
    assert!(error.to_string().contains("lines.count"), "{error}");
    assert_eq!(fs::read_to_string(path)?, summary);
    Ok(())
}

fn option<'a>(args: &'a [String], key: &str) -> Result<&'a Path> {
    args.windows(2)
        .find(|pair| pair[0] == key)
        .map(|pair| Path::new(&pair[1]))
        .ok_or_else(|| format!("缺少参数 {key}").into())
}

fn tool(args: &[String]) -> Result {
    let root = env::current_dir()?.join("crates/demo");
    match args.first().map(String::as_str) {
        Some("show") => println!("stable (default)"),
        Some("component") => println!("llvm-tools (installed)"),
        Some("install") => {
            let bin = option(args, "--root")?.join("bin");
            fs::create_dir_all(&bin)?;
            fs::copy(
                env::current_exe()?,
                bin.join(executable_name("cargo-llvm-cov")),
            )?;
        }
        Some("metadata") => {
            assert!(args.iter().any(|arg| arg == "--all-features"));
            println!(
                "{}",
                json!({
                    "workspace_members": ["demo"],
                    "packages": [{"id":"demo", "name":"demo", "manifest_path":root.join("Cargo.toml"),
                        "targets":[
                            {"kind":["lib"], "src_path":root.join("src/lib.rs")},
                            {"kind":["test"], "src_path":root.join("custom-test.rs")},
                            {"kind":["custom-build"], "src_path":root.join("custom-build.rs")}
                        ]}]
                })
            );
        }
        Some("llvm-cov") => {
            for flag in ["--workspace", "--all-features", "--locked", "--json"] {
                assert!(args.iter().any(|arg| arg == flag), "{args:?}");
            }
            let mut lines = json!({"covered":9,"count":10});
            if Path::new("invalid-metrics").exists() {
                lines = json!({"covered":9});
            }
            let report = json!({"data":[{"files":[
                {"filename":root.join("src/lib.rs"), "summary":{"lines":lines}},
                {"filename":root.join("custom-test.rs"), "summary":{"lines":{"covered":99,"count":100}}},
                {"filename":root.join("custom-build.rs"), "summary":{"lines":{"covered":77,"count":80}}}
            ]}]});
            fs::write(option(args, "--output-path")?, serde_json::to_vec(&report)?)?;
        }
        _ => return Err(format!("意外工具参数 {args:?}").into()),
    }
    Ok(())
}
