//! `yuki-kit` 工作区开发调度入口（薄包装，核心逻辑复用 `yuki-xtask`）。

use std::env;
use std::io::{self, BufRead, Write};
use std::process::ExitCode;

use yuki_xtask::diagnostics::{self, MiriHome, MiriMode, MiriSpec};
use yuki_xtask::layering::{self, LayerSpec, LayeringPolicy};
use yuki_xtask::paths::Project;
use yuki_xtask::{
    Result, hooks, report_exit, run_clippy, run_clippy_locked, run_format, run_rust_tests_locked,
    test_scope,
};

mod ci_test;

const XTASK_PACKAGE: &str = "xtask";
const HOOK_BINARY: &str = "kit-git-hook";
const COVERAGE_BASELINE_PCT: f64 = 85.0;

const CAE_LIBRARIES: &[&str] = &["cae-doe", "cae-fit", "cae-material", "cae-mesh", "cae-post"];

// 与 ai-docs/standards/layering.md 的允许边一同维护。
const LAYERING_POLICY: LayeringPolicy = LayeringPolicy {
    layers: &[
        LayerSpec {
            package: "cae-doe",
            rank: 1,
            allowed: &[],
            zero_required_dependencies: true,
        },
        LayerSpec {
            package: "cae-fit",
            rank: 1,
            allowed: &[],
            zero_required_dependencies: true,
        },
        LayerSpec {
            package: "cae-material",
            rank: 1,
            allowed: &[],
            zero_required_dependencies: true,
        },
        LayerSpec {
            package: "cae-mesh",
            rank: 1,
            allowed: &[],
            zero_required_dependencies: true,
        },
        LayerSpec {
            package: "cae-post",
            rank: 1,
            allowed: &[],
            zero_required_dependencies: true,
        },
        LayerSpec {
            package: "cae-bench",
            rank: 2,
            allowed: CAE_LIBRARIES,
            // 基准程序的普通依赖由元数据测试单独核对。
            zero_required_dependencies: false,
        },
        LayerSpec {
            package: "xtask",
            rank: 3,
            allowed: &[],
            zero_required_dependencies: false,
        },
    ],
    forbidden_engine_prefixes: &[],
    max_engine_free_rank: 1,
    forbidden_product_prefixes: &[],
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
            [scope, option, package, flag]
                if scope == "clippy" && option == "--package" && flag == "--check" =>
            {
                let selected = std::slice::from_ref(package);
                validate_packages(selected)?;
                run_clippy_locked(&project, selected, &ci_test::FEATURE_TEST_PACKAGES)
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
        Some("provision") => provision(&project, &args[1..]),
        Some("ub-check") => run_miri(&project, &args[1..]),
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
        Some("test-plan") => run_test_plan(&project, &args[1..]),
        Some("test-rust") => {
            let selected = match &args[1..] {
                [flag] if flag == "--workspace" => &[][..],
                packages
                    if !packages.is_empty() && !packages.iter().any(|arg| arg.starts_with('-')) =>
                {
                    packages
                }
                other => return Err(format!("未知 test-rust 参数：{other:?}\n{}", usage()).into()),
            };
            validate_packages(selected)?;
            run_rust_tests_locked(&project, selected, &ci_test::FEATURE_TEST_PACKAGES)
        }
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

// 分层检查要求每个成员都登记在此表中，可在启动 Cargo 前拒绝未知包与通配符。
fn validate_packages(packages: &[String]) -> Result {
    for package in packages {
        if !LAYERING_POLICY
            .layers
            .iter()
            .any(|layer| layer.package == package)
        {
            return Err(format!("未知 workspace 包：{package}").into());
        }
    }
    Ok(())
}

fn run_test_plan(project: &Project, args: &[String]) -> Result {
    let [ci, rest @ ..] = args else {
        return test_scope::print_plan(project, None);
    };
    if ci != "--ci" {
        return test_scope::print_plan(project, parse_base_args(args)?);
    }
    let (paths, force_full) = match rest {
        [] => (
            io::stdin()
                .lock()
                .lines()
                .filter(|line| !matches!(line, Ok(path) if path.is_empty()))
                .collect::<io::Result<Vec<_>>>()?,
            false,
        ),
        [flag] if flag == "--force-full" => (Vec::new(), true),
        _ => {
            let base = parse_base_args(rest)?.ok_or("缺少 CI 比较基线")?;
            (
                test_scope::collect_diff_paths(project, base, "HEAD")?,
                false,
            )
        }
    };
    let mut output = io::stdout().lock();
    let policy = test_scope::CiPolicy {
        miri_packages: CAE_LIBRARIES,
        ..Default::default()
    };
    let plan = policy.write_ci_plan(project, &paths, force_full, &mut output)?;
    let selected = CAE_LIBRARIES
        .iter()
        .copied()
        .filter(|&name| plan.full_scope || plan.packages.contains(name))
        .collect::<Vec<_>>();
    writeln!(output, "miri_packages={}", selected.join(" "))?;
    Ok(())
}

fn provision(project: &Project, args: &[String]) -> Result {
    let home = MiriHome::Isolated;
    match args {
        [flag] if flag == "--miri" => home.prepare(project),
        [flag, info] if flag == "--miri" && info == "--cache-info" => {
            let cache = yuki_xtask::provision::Tool::Miri(home)
                .cache(project)?
                .ok_or("没有独立缓存")?;
            let path = cache.directory.strip_prefix(project.root())?;
            println!("key={}\npath={}", cache.key, path.display());
            Ok(())
        }
        _ => Err(format!("未知 provision 参数：{args:?}").into()),
    }
}

fn miri_options(args: &[String]) -> Result<(MiriHome, MiriMode, Vec<&str>)> {
    let mut home = MiriHome::Shared;
    let mut mode = MiriMode::Full;
    let mut packages = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--isolated" if home == MiriHome::Shared => home = MiriHome::Isolated,
            "--quick" if mode == MiriMode::Full => mode = MiriMode::Quick,
            name if CAE_LIBRARIES.contains(&name) => {
                if !packages.contains(&name) {
                    packages.push(name);
                }
            }
            _ => return Err(format!("未知或重复的 Miri 参数：{arg:?}").into()),
        }
    }
    if packages.is_empty() {
        packages.extend_from_slice(CAE_LIBRARIES);
    }
    Ok((home, mode, packages))
}

fn run_miri(project: &Project, args: &[String]) -> Result {
    let (home, mode, packages) = miri_options(args)?;
    home.run(
        project,
        mode,
        &MiriSpec {
            lib_packages: &packages,
            bin_targets: &[],
        },
    )
}

fn usage() -> &'static str {
    "用法：cargo <format|lint|quality|provision|ub-check|coverage|dependency-audit|test-plan|test-rust|verify-changed|ci-test|hooks>\n\
     - cargo format [--check]\n\
     - cargo lint [layering|clippy [--package <pkg>]] --check\n\
     - cargo quality\n\
     - cargo provision --miri [--cache-info]\n\
     - cargo ub-check [--isolated] [--quick] [package ...]\n\
     - cargo coverage\n\
     - cargo dependency-audit\n\
     - cargo test-plan [--base <ref> | --ci [--force-full | --base <ref>]]\n\
     - cargo test-rust <--workspace | package ...>\n\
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
        [flag, reference]
            if flag == "--base" && !reference.trim().is_empty() && !reference.starts_with('-') =>
        {
            Ok(Some(reference.as_str()))
        }
        _ => Err(format!("未知参数：{args:?}\n{}", usage()).into()),
    }
}
