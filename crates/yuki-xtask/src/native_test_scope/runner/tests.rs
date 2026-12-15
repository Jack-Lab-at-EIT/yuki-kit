use super::*;
use std::collections::VecDeque;
use std::process::ExitStatus;

const GRAPH: &str = "module\ta\nmodule\tb\nedge\ta\tb\ntest\ta\tA\ntest\ta\tA\ntest\tb\tB";
const INPUT: &str = r#"{"direct":["a"],"tests_only":[],"downstream":[]}"#;
const FIRST: &str = r#"{"tests":[
    {"name":"unbuilt"},
    {"name":"case1","command":["cmake","TEST_EXECUTABLE=C:\\build dir\\A.exe"]},
    {"name":"B"},
    {"name":"case2","command":["A"]}
]}"#;

#[derive(Default)]
struct Fake {
    calls: Vec<String>,
    reports: VecDeque<Output>,
    fail: Option<&'static str>,
}

impl Fake {
    fn with_report(json: &str) -> Self {
        Self {
            reports: VecDeque::from([report(json)]),
            ..Self::default()
        }
    }
}

fn report(json: &str) -> Output {
    Output {
        status: ExitStatus::default(),
        stdout: json.as_bytes().to_vec(),
        stderr: Vec::new(),
    }
}

impl Runner for Fake {
    fn fallback(&mut self, reason: String) -> crate::Result {
        self.calls.push(format!("full: {reason}"));
        Ok(())
    }

    fn build(&mut self, layer: &str, groups: &BTreeSet<String>) -> crate::Result {
        self.calls.push(format!("{layer} build {groups:?}"));
        if self.fail == Some("build") {
            return Err("build failed".into());
        }
        Ok(())
    }

    fn discover(&mut self) -> std::io::Result<Output> {
        self.calls.push("discover".into());
        self.reports
            .pop_front()
            .ok_or_else(|| std::io::Error::other("no report"))
    }

    fn group(&self, name: &str, command: &[String]) -> Option<String> {
        if name == "B" {
            return Some(name.into());
        }
        command
            .iter()
            .any(|arg| matches!(arg.as_str(), "A" | r"C:\build dir\A.exe"))
            .then(|| "A".into())
    }

    fn execute(&mut self, layer: &str, indices: &[usize]) -> crate::Result {
        self.calls.push(format!("{layer} run {indices:?}"));
        if self.fail == Some("execute") {
            return Err("execution failed".into());
        }
        Ok(())
    }
}

#[test]
fn builds_then_rediscovers_for_each_layer() -> crate::Result {
    let mut fake = Fake::with_report(FIRST);
    fake.reports
        .push_back(report(r#"{"tests":[{"name":"B"}]}"#));
    run(
        Selection::from_manifest(GRAPH, INPUT),
        "all".parse()?,
        &mut fake,
    )?;
    assert_eq!(
        fake.calls,
        [
            r#"L1 build {"A"}"#,
            "discover",
            "L1 run [2, 4]",
            r#"L2 build {"B"}"#,
            "discover",
            "L2 run [1]"
        ]
    );
    for (level, last) in [("l1", "L1 run [2, 4]"), ("l2", "L2 run [3]")] {
        let mut fake = Fake::with_report(FIRST);
        run(
            Selection::from_manifest(GRAPH, INPUT),
            level.parse()?,
            &mut fake,
        )?;
        assert_eq!(fake.calls.len(), 3);
        assert_eq!(fake.calls[2], last);
    }
    assert!("unknown".parse::<Levels>().is_err());
    Ok(())
}

#[test]
fn distinguishes_empty_layer_from_unavailable_plan() -> crate::Result {
    let mut fake = Fake::default();
    let tests_only = r#"{"direct":[],"tests_only":["a"],"downstream":[]}"#;
    run(
        Selection::from_manifest(GRAPH, tests_only),
        Levels::L2,
        &mut fake,
    )?;
    assert!(fake.calls.is_empty());
    run(Selection::from_manifest("", INPUT), Levels::All, &mut fake)?;
    assert_eq!(fake.calls, ["full: empty native graph"]);
    for invalid in [
        "{}",
        r#"[["a"],[],[]]"#,
        r#"{"direct":[],"tests_only":[],"downstream":[]}"#,
        r#"{"direct":["a"],"tests_only":[],"downstream":[],"other":[]}"#,
    ] {
        assert!(Selection::from_manifest(GRAPH, invalid).is_err());
    }
    Ok(())
}

#[test]
fn discovery_failure_preserves_status_and_diagnostics() -> crate::Result {
    let mut input = report(FIRST);
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        input.status = ExitStatus::from_raw(17 << 8);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::ExitStatusExt;
        input.status = ExitStatus::from_raw(17);
    }
    let status = input.status.to_string();
    input.stderr = b"discovery crashed".to_vec();
    let mut fake = Fake {
        reports: VecDeque::from([input]),
        ..Fake::default()
    };
    let error = run(
        Selection::from_manifest(GRAPH, INPUT),
        Levels::All,
        &mut fake,
    )
    .err()
    .ok_or("expected runner error")?
    .to_string();
    assert!(error.contains(&status) && error.contains("discovery crashed"));
    assert_eq!(fake.calls, [r#"L1 build {"A"}"#, "discover"]);
    Ok(())
}

#[test]
fn never_falls_back_after_build_begins() -> crate::Result {
    for (json, fail, message, calls) in [
        (FIRST, Some("build"), "build failed", 1),
        ("{}", None, "tests", 2),
        (r#"{"tests":[["A", ["A"]]]}"#, None, "missing name", 2),
        (
            r#"{"tests":[{"name":"A","command":[3]}]}"#,
            None,
            "invalid command",
            2,
        ),
        (r#"{"tests":[]}"#, None, "missing groups", 2),
        (r#"{"tests":[{"name":"B"}]}"#, None, "missing groups", 2),
        (FIRST, Some("execute"), "execution failed", 3),
    ] {
        let mut fake = Fake::with_report(json);
        fake.fail = fail;
        let error = run(
            Selection::from_manifest(GRAPH, INPUT),
            Levels::All,
            &mut fake,
        )
        .err()
        .ok_or("expected runner error")?;
        assert!(error.to_string().contains(message), "{error}");
        assert_eq!(fake.calls.len(), calls);
    }
    Ok(())
}
