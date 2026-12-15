//! 根据产品提供的构建、发现与执行操作，分层运行选中的 CTest 组。

use super::{Graph, Selection};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::process::Output;

impl Selection {
    /// 解析 TSV 构建图及包含 direct、tests_only、downstream 三个字符串数组的 JSON 对象。
    /// 字段必须齐全且至少有一个输入。图或输入不可用时将错误交给 [run] 可由产品决定回退。
    pub fn from_manifest(manifest: &str, inputs: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Inputs {
            direct: BTreeSet<String>,
            tests_only: BTreeSet<String>,
            downstream: BTreeSet<String>,
        }
        // serde 也接受用位置数组表示结构体，此处只接受具名集合。
        if !inputs.trim_start().starts_with('{') {
            return Err("native inputs must be a JSON object".into());
        }
        let inputs: Inputs = serde_json::from_str(inputs).map_err(|e| e.to_string())?;
        if inputs.direct.is_empty() && inputs.tests_only.is_empty() && inputs.downstream.is_empty()
        {
            return Err("empty native inputs".into());
        }
        Graph::parse(manifest)?.select(&inputs.direct, &inputs.tests_only, &inputs.downstream)
    }
}

/// 选择要运行的层，接受 `l1`、`l2` 或 `all`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Levels {
    /// 仅直接输入。
    L1,
    /// 仅下游输入。
    L2,
    /// 依次执行两层。
    All,
}

impl std::str::FromStr for Levels {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, String> {
        match value {
            "l1" => Ok(Self::L1),
            "l2" => Ok(Self::L2),
            "all" => Ok(Self::All),
            _ => Err(format!("unknown native test level {value:?}")),
        }
    }
}

/// 产品负责选择构建目标、工具环境和组名规则。构建与执行遇到非零退出状态须返回错误。
pub trait Runner {
    /// 仅在无法生成选测计划时调用。可改为执行全量套件，默认返回原错误。
    fn fallback(&mut self, reason: String) -> crate::Result {
        Err(reason.into())
    }

    /// 构建本层所需目标。无需构建的测试组可略过构建。
    fn build(&mut self, layer: &str, groups: &BTreeSet<String>) -> crate::Result;

    /// 返回本次 `ctest --show-only=json-v1` 的完整输出，由 [run] 检查退出状态。
    fn discover(&mut self) -> std::io::Result<Output>;

    /// 通过测试名及命令参数识别所属组。未构建项可能没有命令。
    /// 参数已移除 Windows PRE_TEST 包装使用的 `TEST_EXECUTABLE=` 前缀。
    fn group(&self, name: &str, command: &[String]) -> Option<String>;

    /// 按本层清单中从 1 开始的精确编号执行测试。编号非空且按升序排列。
    fn execute(&mut self, layer: &str, indices: &[usize]) -> crate::Result;
}

/// 每层先构建再发现。空层不调用 runner。全量回退仅适用于传入的计划错误。
///
/// # Errors
/// 回退失败、构建错误、发现失败、清单无效、缺组或执行失败均立即中止。
pub fn run(
    selection: Result<Selection, String>,
    levels: Levels,
    runner: &mut impl Runner,
) -> crate::Result {
    let selection = match selection {
        Ok(selection) => selection,
        Err(reason) => return runner.fallback(reason),
    };
    for (level, label, groups) in [
        (Levels::L1, "L1", selection.l1),
        (Levels::L2, "L2", selection.l2),
    ] {
        if groups.is_empty() || (levels != Levels::All && levels != level) {
            continue;
        }
        runner.build(label, &groups)?;
        // 延迟发现会插入新用例，上一层的编号不再有效。
        let output = runner
            .discover()
            .map_err(|e| format!("{label} CTest discovery: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "{label} CTest discovery failed ({}): {}\n{}",
                output.status,
                String::from_utf8_lossy(&output.stderr),
                String::from_utf8_lossy(&output.stdout)
            )
            .into());
        }
        let indices = indices(&output.stdout, &groups, runner)
            .map_err(|e| format!("{label} CTest inventory: {e}"))?;
        runner.execute(label, &indices)?;
    }
    Ok(())
}

fn indices(
    bytes: &[u8],
    groups: &BTreeSet<String>,
    runner: &impl Runner,
) -> Result<Vec<usize>, String> {
    let inventory: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let tests = inventory["tests"].as_array().ok_or("missing tests array")?;
    let mut missing = groups.clone();
    let mut indices = Vec::new();
    for (index, test) in tests.iter().enumerate() {
        let name = test["name"]
            .as_str()
            .ok_or_else(|| format!("missing name for test {}", index + 1))?;
        let mut command: Vec<String> = match test.get("command") {
            Some(value) => {
                Vec::deserialize(value).map_err(|e| format!("invalid command for {name}: {e}"))?
            }
            None => Vec::new(),
        };
        for arg in &mut command {
            if let Some(path) = arg.strip_prefix("TEST_EXECUTABLE=") {
                *arg = path.to_owned();
            }
        }
        if let Some(group) = runner.group(name, &command)
            && groups.contains(&group)
        {
            missing.remove(&group);
            indices.push(index + 1);
        }
    }
    if !missing.is_empty() {
        return Err(format!("missing groups {missing:?}"));
    }
    Ok(indices)
}

#[cfg(all(test, any(unix, windows)))]
mod tests;
