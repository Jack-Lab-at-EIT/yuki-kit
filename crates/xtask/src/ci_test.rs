//! PR 选测与完整质量检查共用默认和全 feature 测试策略。

use yuki_xtask::metadata;
use yuki_xtask::paths::Project;
use yuki_xtask::{Result, run_rust_tests_locked, test_scope};

pub(super) const FEATURE_TEST_PACKAGES: [&str; 1] = ["xtask"];

// CI 已按路径过滤纯文档提交。进入测试作业后，空计划也必须执行测试。
fn selected_packages(plan: &test_scope::ChangePlan) -> Option<Vec<String>> {
    (!plan.full_scope && !plan.packages.is_empty()).then(|| plan.packages.iter().cloned().collect())
}

/// 运行整个工作区的默认测试，再逐个验证含可选 feature 的包。
pub(super) fn run_full(project: &Project) -> Result {
    run_rust_tests_locked(project, &[], &FEATURE_TEST_PACKAGES)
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
    run_rust_tests_locked(project, &packages, &FEATURE_TEST_PACKAGES)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::selected_packages;
    use crate::parse_base_args;
    use yuki_xtask::test_scope::ChangePlan;

    #[test]
    fn path_dependencies_stay_inside_the_workspace() -> yuki_xtask::Result {
        let project = super::Project::from_xtask_manifest(env!("CARGO_MANIFEST_DIR"))?;
        let workspace = super::metadata::WorkspaceMetadata::load_no_deps(&project)?;
        for package in &workspace.packages {
            if package.name == "cae-bench" {
                let mut expected = BTreeSet::from_iter(crate::CAE_LIBRARIES.iter().copied());
                expected.insert("yuki-perf");
                for dep in &package.dependencies {
                    assert!(
                        dep.kind.is_none()
                            && expected.remove(dep.name.as_str())
                            && dep.path.is_some() == (dep.name != "yuki-perf"),
                        "意外的基准依赖 {dep:?}"
                    );
                }
                assert!(expected.is_empty(), "缺少基准依赖 {expected:?}");
            }
            for dependency in &package.dependencies {
                if let Some(path) = &dependency.path {
                    assert!(
                        workspace.packages.iter().any(|member| {
                            member.name == dependency.name && member.directory == *path
                        }),
                        "{} 引用了工作区外的路径依赖 {} ({})",
                        package.name,
                        dependency.name,
                        path.display()
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn miri_selection() -> yuki_xtask::Result {
        use crate::{CAE_LIBRARIES, MiriHome, MiriMode, miri_options};
        assert_eq!(
            miri_options(&[])?,
            (MiriHome::Shared, MiriMode::Full, CAE_LIBRARIES.to_vec())
        );
        let args = ["--isolated", "--quick", "cae-fit", "cae-fit"].map(String::from);
        assert_eq!(
            miri_options(&args)?,
            (MiriHome::Isolated, MiriMode::Quick, vec!["cae-fit"])
        );
        for arg in ["--quick", "--isolated", "cae-bench", ""] {
            assert!(miri_options(&[arg.into(), arg.into()]).is_err());
        }
        let project = super::Project::from_xtask_manifest(env!("CARGO_MANIFEST_DIR"))?;
        assert!(crate::provision(&project, &["--cache-info".into()]).is_err());
        Ok(())
    }

    fn plan(full_scope: bool, packages: &[&str]) -> ChangePlan {
        let packages = packages
            .iter()
            .map(|package| (*package).to_owned())
            .collect::<BTreeSet<_>>();
        let (packages_l1, packages_l2) = if full_scope {
            (BTreeSet::new(), packages.clone())
        } else {
            (packages.clone(), BTreeSet::new())
        };
        ChangePlan {
            full_scope,
            docs_only: false,
            hooks: false,
            packages_l1,
            packages_l2,
            packages,
        }
    }

    #[test]
    fn empty_plan_falls_back_to_full_scope() {
        assert_eq!(selected_packages(&plan(false, &[])), None);
    }

    #[test]
    fn global_plan_overrides_package_selection() {
        assert_eq!(selected_packages(&plan(true, &["cae-mesh"])), None);
    }

    #[test]
    fn package_plan_keeps_only_selected_packages() {
        let selection = selected_packages(&plan(false, &["cae-mesh"]));
        assert_eq!(selection, Some(vec!["cae-mesh".to_owned()]));
    }

    #[test]
    fn base_arguments_accept_full_and_base_modes() -> yuki_xtask::Result {
        assert_eq!(parse_base_args(&[])?, None);
        let base = ["--base", "origin/main"].map(str::to_owned);
        assert_eq!(parse_base_args(&base)?, Some("origin/main"));
        Ok(())
    }

    #[test]
    fn base_arguments_reject_missing_or_extra_values() {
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
