//! PR 选测与完整质量检查共用默认和全 feature 测试策略。

use yuki_xtask::metadata;
use yuki_xtask::paths::Project;
use yuki_xtask::{Result, command, test_scope};

const FEATURE_TEST_PACKAGES: [&str; 2] = ["yuki-platform", "yuki-xtask"];

/// 只接受单个非空基线，避免参数错误导致意外切换测试范围。
pub(super) fn parse_base_args(args: &[String]) -> Result<Option<&str>> {
    match args {
        [] => Ok(None),
        [flag, reference] if flag == "--base" && !reference.is_empty() => {
            Ok(Some(reference.as_str()))
        }
        _ => Err(format!("未知 ci-test 参数：{args:?}\n用法：cargo ci-test [--base <ref>]").into()),
    }
}

// CI 已按路径过滤纯文档提交。进入测试作业后，空计划也必须执行测试。
fn selected_packages(plan: &test_scope::ChangePlan) -> Option<Vec<String>> {
    (!plan.full_scope && !plan.packages.is_empty()).then(|| plan.packages.iter().cloned().collect())
}

/// 运行整个工作区的默认测试，再逐个验证含可选 feature 的共享库。
pub(super) fn run_full(project: &Project) -> Result {
    run_default_tests(project, None)?;
    run_feature_tests(project, &FEATURE_TEST_PACKAGES)
}

/// 按 Git 基线选择变更包及其消费者。省略基线时全量执行，基线解析失败时返回错误。
pub(super) fn run(project: &Project, base: Option<&str>) -> Result {
    let Some(base) = base else {
        return run_full(project);
    };

    let changed = test_scope::collect_changed_paths(project, Some(base))?;
    if changed.is_empty() {
        println!("变更路径为空，回退到完整测试。");
        return run_full(project);
    }

    // 包归属和消费者闭包必须使用同一次解析得到的锁定依赖图。
    let resolved = metadata::load_resolved_locked(project)?;
    let workspace = metadata::parse_workspace_metadata(&resolved)?;
    let plan =
        test_scope::plan_for_paths_with_resolved(&changed, &workspace, project.root(), &resolved)?;
    let Some(packages) = selected_packages(&plan) else {
        println!("变更计划为空或包含公共 / 未知构建输入，回退到完整测试。");
        return run_full(project);
    };

    println!("CI 默认测试包：{}", packages.join(","));
    run_default_tests(project, Some(&packages))?;
    let feature_packages = FEATURE_TEST_PACKAGES
        .iter()
        .copied()
        .filter(|package| packages.iter().any(|selected| selected == package))
        .collect::<Vec<_>>();
    run_feature_tests(project, &feature_packages)
}

fn run_default_tests(project: &Project, packages: Option<&[String]>) -> Result {
    let mut test = project.cargo();
    test.args(["test", "--locked"]);
    match packages {
        Some(packages) => {
            for package in packages {
                test.args(["-p", package]);
            }
        }
        None => {
            test.arg("--workspace");
        }
    }
    command::run(&mut test)
}

fn run_feature_tests(project: &Project, packages: &[&str]) -> Result {
    for package in packages {
        command::run(
            project
                .cargo()
                .args(["test", "--locked", "-p", package, "--all-features"]),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{parse_base_args, selected_packages};
    use yuki_xtask::test_scope::ChangePlan;

    fn plan(full_scope: bool, packages: &[&str]) -> ChangePlan {
        ChangePlan {
            full_scope,
            docs_only: false,
            hooks: false,
            packages: packages
                .iter()
                .map(|package| (*package).to_owned())
                .collect::<BTreeSet<_>>(),
        }
    }

    #[test]
    fn empty_plan_falls_back_to_full_scope() {
        assert_eq!(selected_packages(&plan(false, &[])), None);
    }

    #[test]
    fn global_plan_overrides_package_selection() {
        assert_eq!(selected_packages(&plan(true, &["yuki-platform"])), None);
    }

    #[test]
    fn package_plan_keeps_only_selected_packages() {
        let selection = selected_packages(&plan(false, &["yuki-platform"]));
        assert_eq!(selection, Some(vec!["yuki-platform".to_owned()]));
    }

    #[test]
    fn ci_test_arguments_accept_full_and_base_modes() -> yuki_xtask::Result {
        assert_eq!(parse_base_args(&[])?, None);
        let base = ["--base", "origin/main"].map(str::to_owned);
        assert_eq!(parse_base_args(&base)?, Some("origin/main"));
        Ok(())
    }

    #[test]
    fn ci_test_arguments_reject_missing_or_extra_values() {
        for args in [
            vec!["--base".to_owned()],
            vec!["--base".to_owned(), String::new()],
            vec!["unexpected".to_owned()],
            vec!["--base".to_owned(), "main".to_owned(), "extra".to_owned()],
        ] {
            assert!(parse_base_args(&args).is_err());
        }
    }
}
