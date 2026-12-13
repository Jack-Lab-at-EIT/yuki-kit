//! `yuki-kit` 工作区开发调度入口（薄包装，核心逻辑复用 `yuki-xtask`）。

use std::env;
use std::process::ExitCode;

use yuki_xtask::diagnostics::{self, MiriSpec};
use yuki_xtask::layering::{self, LayerSpec, LayeringPolicy};
use yuki_xtask::paths::Project;
use yuki_xtask::{Result, command, hooks, report_exit, run_clippy, run_format, test_scope};

mod ci_test;

const XTASK_PACKAGE: &str = "xtask";
const HOOK_BINARY: &str = "kit-git-hook";
const COVERAGE_BASELINE_PCT: f64 = 85.0;

// 与 ai-docs/standards/layering.md 的允许边一同维护。
const LAYERING_POLICY: LayeringPolicy = LayeringPolicy {
    layers: &[
        LayerSpec {
            package: "cae-mesh",
            rank: 1,
            allowed: &[],
            zero_required_dependencies: true,
        },
        LayerSpec {
            package: "yuki-platform",
            rank: 1,
            allowed: &[],
            zero_required_dependencies: true,
        },
        LayerSpec {
            package: "yuki-xtask",
            rank: 2,
            allowed: &["yuki-platform"],
            zero_required_dependencies: false,
        },
        LayerSpec {
            package: "xtask",
            rank: 3,
            allowed: &["yuki-xtask"],
            zero_required_dependencies: false,
        },
    ],
    forbidden_engine_prefixes: &[],
    max_engine_free_rank: 1,
    forbidden_product_prefixes: &["panta-"],
};

const MIRI_SPEC: MiriSpec<'static> = MiriSpec {
    lib_packages: &["cae-mesh", "yuki-xtask"],
    bin_targets: &[],
};

fn main() -> ExitCode {
    report_exit(dispatch())
}

fn dispatch() -> Result {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let project = Project::from_xtask_manifest(env!("CARGO_MANIFEST_DIR"))?;
    match args.first().map(String::as_str) {
        Some("format") => match &args[1..] {
            [] => run_format(&project, false),
            [flag] if flag == "--check" => run_format(&project, true),
            other => Err(format!("未知 format 参数：{other:?}\n{}", usage()).into()),
        },
        Some("lint") => match &args[1..] {
            [flag] if flag == "--check" => {
                layering::check(&project, &LAYERING_POLICY)?;
                run_clippy(&project, &[], true)
            }
            [scope, flag] if scope == "layering" && flag == "--check" => {
                layering::check(&project, &LAYERING_POLICY)
            }
            [scope, flag] if scope == "clippy" && flag == "--check" => {
                run_clippy(&project, &[], true)
            }
            other => Err(format!("未知 lint 参数：{other:?}\n{}", usage()).into()),
        },
        Some("quality") => {
            reject_extra_args("quality", &args[1..])?;
            run_format(&project, true)?;
            layering::check(&project, &LAYERING_POLICY)?;
            run_clippy(&project, &[], true)?;
            ci_test::run_full(&project)?;
            hooks::check_build(&project, XTASK_PACKAGE, HOOK_BINARY, true)
        }
        Some("ub-check") => {
            reject_extra_args("ub-check", &args[1..])?;
            run_miri(&project)
        }
        Some("coverage") => {
            reject_extra_args("coverage", &args[1..])?;
            diagnostics::coverage(&project, COVERAGE_BASELINE_PCT)
        }
        #[cfg(any(feature = "llvm", feature = "qt"))]
        Some("assets") => run_assets(&project, &args[1..]),
        Some("dependency-audit") => {
            reject_extra_args("dependency-audit", &args[1..])?;
            diagnostics::dependency_audit(&project, "deny.toml")
        }
        Some("test-plan") => test_scope::print_plan(&project, parse_base_args(&args[1..])?),
        Some("verify-changed") => test_scope::verify_changed(
            &project,
            parse_base_args(&args[1..])?,
            &LAYERING_POLICY,
            XTASK_PACKAGE,
            HOOK_BINARY,
        ),
        Some("ci-test") => ci_test::run(&project, parse_base_args(&args[1..])?),
        Some("hooks") => match &args[1..] {
            [sub] if sub == "install" => hooks::install(&project, XTASK_PACKAGE, HOOK_BINARY, true),
            [sub] if sub == "check" => {
                hooks::check_build(&project, XTASK_PACKAGE, HOOK_BINARY, true)
            }
            other => Err(format!("未知 hooks 参数：{other:?}\n{}", usage()).into()),
        },
        _ => Err(usage().into()),
    }
}

#[cfg(any(feature = "llvm", feature = "qt"))]
fn run_assets(project: &Project, arguments: &[String]) -> Result {
    use std::path::Path;

    let (name, extractor) =
        match arguments {
            #[cfg(feature = "qt")]
            [name, flag] if name == "qt" && flag == "--version" => {
                println!("{}", yuki_xtask::assets::qt::VERSION);
                return Ok(());
            }
            [name] => (name.as_str(), None),
            [name, flag, extractor] if flag == "--extractor" => {
                (name.as_str(), Some(Path::new(extractor)))
            }
            _ => return Err(
                "用法：xtask assets <llvm|qt> [--extractor <路径>] 或 xtask assets qt --version"
                    .into(),
            ),
        };
    let root = match name {
        #[cfg(feature = "llvm")]
        "llvm" => yuki_xtask::assets::llvm::install(project, extractor)?,
        #[cfg(feature = "qt")]
        "qt" => yuki_xtask::assets::qt::install(project, extractor)?,
        other => return Err(format!("制品 {other:?} 未启用；请启用对应 Cargo feature").into()),
    };
    println!("{}", root.display());
    Ok(())
}

fn run_miri(project: &Project) -> Result {
    diagnostics::miri(project, &MIRI_SPEC)?;
    let mut command = diagnostics::miri_command(project);
    command.env("MIRIFLAGS", "-Zmiri-disable-isolation").args([
        "test",
        "--locked",
        "-p",
        "yuki-platform",
        "--features",
        "crash-reporting",
        "--lib",
        "--test",
        "crash_handler",
    ]);
    command::run(&mut command)
}

fn usage() -> &'static str {
    "用法：cargo <format|lint|quality|ub-check|coverage|dependency-audit|test-plan|verify-changed|ci-test|hooks>\n\
     - cargo format [--check]\n\
     - cargo lint [layering|clippy] --check\n\
     - cargo quality\n\
     - cargo ub-check\n\
     - cargo coverage\n\
     - cargo dependency-audit\n\
     - cargo test-plan [--base <ref>]\n\
     - cargo verify-changed [--base <ref>]\n\
     - cargo ci-test [--base <ref>]\n\
     - cargo hooks <install|check>\n\
     - cargo run --locked -p xtask --features <llvm|qt> -- assets <llvm|qt> [--extractor <路径>]\n\
     - cargo run --locked -p xtask --features qt -- assets qt --version"
}

fn reject_extra_args(name: &str, args: &[String]) -> Result {
    if args.is_empty() {
        Ok(())
    } else {
        Err(format!("{name} 不接受额外参数：{args:?}").into())
    }
}

/// 只接受单个非空基线，避免参数错误导致意外切换测试范围。
fn parse_base_args(args: &[String]) -> Result<Option<&str>> {
    match args {
        [] => Ok(None),
        [flag, reference] if flag == "--base" && !reference.is_empty() => {
            Ok(Some(reference.as_str()))
        }
        _ => Err(format!("未知参数：{args:?}\n{}", usage()).into()),
    }
}
