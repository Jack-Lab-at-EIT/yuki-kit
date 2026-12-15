//! 从配置后的构建图选择两层互斥的原生测试组。
//!
//! 产品将 CMake target 归并到模块，补充运行时边，并为每个可单独执行的
//! CTest 组提供稳定标识。这里不读取源码，也不要求本机装有 CMake 或 Qt。

use std::collections::{BTreeMap, BTreeSet};

use crate::test_scope::split_l1_l2;

mod runner;
pub use runner::{Levels, Runner, run};

/// 已声明的模块、反向消费关系与各模块拥有的测试组。
#[derive(Debug)]
pub struct Graph {
    consumers: BTreeMap<String, BTreeSet<String>>,
    tests: BTreeMap<String, BTreeSet<String>>,
}

/// L1 优先，每个测试组最多执行一次。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// 直接修改的模块及仅测试输入对应的组。
    pub l1: BTreeSet<String>,
    /// 间接消费者以及跨域输入指定的下游组。
    pub l2: BTreeSet<String>,
}

impl Graph {
    /// 读取逐行、制表符分隔的构建清单，顺序任意。
    /// 记录分别为 `module 名称`、`edge 提供方 消费方`、`test 模块 组名`。
    /// 同一组可归属多个模块，重复记录幂等。
    ///
    /// # Errors
    /// 空清单、字段不合法、引用未声明的模块或模块没有测试组时返回错误。
    pub fn parse(manifest: &str) -> Result<Self, String> {
        let mut graph = Self {
            consumers: BTreeMap::new(),
            tests: BTreeMap::new(),
        };
        let mut groups = Vec::new();
        let mut used = BTreeSet::new();
        for (index, line) in manifest.lines().enumerate() {
            let fields: Vec<_> = line.split('\t').collect();
            if fields.iter().any(|s| s.is_empty() || s.trim() != *s) {
                return Err(format!("invalid field on line {}", index + 1));
            }
            match fields.as_slice() {
                ["module", name] => {
                    graph.tests.entry((*name).into()).or_default();
                }
                ["edge", from, to] => {
                    used.extend([*from, *to]);
                    graph
                        .consumers
                        .entry((*from).into())
                        .or_default()
                        .insert((*to).into());
                }
                ["test", owner, group] => {
                    used.insert(*owner);
                    groups.push((*owner, *group));
                }
                _ => return Err(format!("invalid record on line {}", index + 1)),
            }
        }
        if graph.tests.is_empty() {
            return Err("empty native graph".into());
        }
        graph.validate(used)?;
        for (owner, group) in groups {
            graph
                .tests
                .entry(owner.into())
                .or_default()
                .insert(group.into());
        }
        for (module, tests) in &graph.tests {
            if tests.is_empty() {
                return Err(format!("missing tests for {module}"));
            }
        }
        Ok(graph)
    }

    fn validate<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
        for name in names {
            if !self.tests.contains_key(name) {
                return Err(format!("unknown native module {name}"));
            }
        }
        Ok(())
    }

    /// 输入均为模块名。生产输入和跨域输入沿反向边传播，测试专用输入不传播。
    ///
    /// # Errors
    /// 任一输入未声明时返回错误，调用方应扩大范围或中止执行。
    pub fn select(
        &self,
        direct: &BTreeSet<String>,
        tests_only: &BTreeSet<String>,
        downstream: &BTreeSet<String>,
    ) -> Result<Selection, String> {
        let roots: BTreeSet<_> = direct.union(downstream).cloned().collect();
        self.validate(roots.iter().chain(tests_only).map(String::as_str))?;
        let (_, indirect) = split_l1_l2(&roots, &self.consumers);
        let mut result = Selection::default();
        for module in direct.union(tests_only) {
            result.l1.extend(self.tests[module].iter().cloned());
        }
        for module in downstream.union(&indirect) {
            result
                .l2
                .extend(self.tests[module].difference(&result.l1).cloned());
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRAPH: &str = "edge\ta\tb\nedge\tb\tc\nedge\tc\tb\nmodule\ta\nmodule\tb\nmodule\tc\ntest\ta\tA\ntest\tb\tA\ntest\tb\tB\ntest\tc\tC\n";

    fn names(values: &[&str]) -> BTreeSet<String> {
        values.iter().map(|s| (*s).into()).collect()
    }

    #[test]
    fn isolates_tests_and_deduplicates_cycles() -> Result<(), String> {
        let graph = Graph::parse(GRAPH)?;
        let empty = names(&[]);
        let a = names(&["a"]);
        assert_eq!(graph.select(&empty, &empty, &empty)?, Selection::default());
        assert_eq!(
            graph.select(&a, &empty, &empty)?,
            Selection {
                l1: names(&["A"]),
                l2: names(&["B", "C"])
            }
        );
        assert_eq!(
            graph.select(&empty, &a, &empty)?,
            Selection {
                l1: names(&["A"]),
                l2: empty.clone()
            }
        );
        assert_eq!(
            graph.select(&empty, &names(&["b"]), &a)?,
            Selection {
                l1: names(&["A", "B"]),
                l2: names(&["C"])
            }
        );
        assert!(graph.select(&empty, &empty, &names(&["x"])).is_err());
        Ok(())
    }

    #[test]
    fn incomplete_graphs_fail_closed() {
        for invalid in [
            "",
            "module\tx",
            "unknown",
            "module\t",
            "edge\ta\tx",
            "test\tx\tA",
        ] {
            assert!(Graph::parse(invalid).is_err());
            if !invalid.is_empty() {
                assert!(Graph::parse(&format!("{GRAPH}{invalid}")).is_err());
            }
        }
    }
}
