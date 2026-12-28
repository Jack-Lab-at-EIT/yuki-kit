# 062 · 作用域计时与五库性能测试

- 状态：done
- 依赖：[061](061-cae-hotpaths.md)
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

按[分层规范](../standards/layering.md)新增独立的 test-perf。计时库只用标准库，示例通过开发依赖调用五库。计算库不依赖计时工具。使用显式的每线程计时器、退出守卫和可合并统计，在合成输入上复测热点。

## 实施与验收

- [x] 覆盖关闭、嵌套、提前返回、线程汇总和批量测试，测量埋点成本。
- [x] 将短操作批量计时和两版交替对照纳入公共接口，验证调用次数、展开、关闭、交替顺序和批均值分位，分离读钟与多线程争用开销。
- [x] 五库可复跑，使用测量结果优化热点，数值与错误保持一致。
- [x] 同步分层、选测、Miri、架构、基准与独立评审。

## 验证与评审

2026-12-27，工作区根目录，macOS arm64，Rust 1.101.0。

- 主代理实现计时器、批量与交替对照、埋点成本示例和直方图优化。三位实施代理分别负责五库示例、CI 与并发对照。代理实际模型和推理强度未知。
- 开发依赖仅为工作区五库。上游零依赖规则也拒绝开发边，改用分层白名单和元数据测试核对路径及种类。同步 Miri 及 L2 选测。无接口替换或兼容例外。
- 运行 [overhead 与 contention](../benchmark/test-perf/README.md) 和 [cae](https://github.com/Jack-Lab-at-EIT/yuki-kit/blob/79cdf14d4014fb624a27323c72643fa65d5a6140/ai-docs/benchmark/test-perf/suite.md) 三个优化构建示例。针对等宽直方图复测 5,760 次对照，结果与错误均一致。保留边界复核与二分回退。
- 分领域只读检查覆盖计时、并发、依赖、选测及直方图。补充多次批量、panic 展开、极端跨度和实际边界回归，说明计时条件及局限。
- 追加复核后，开销示例显式消费累计耗时和次数，重新测量三轮。Clippy 首次拒绝非零整数除法中冗余的 get，已去掉并复验。最终独立只读评审覆盖全部 39 个文件，未发现阻断问题。
- `cargo test-plan`、`cargo verify-changed`、`cargo quality`、`cargo dependency-audit`、`cargo coverage` 均通过。工作区行覆盖率 93.7%，test-perf 98.9%（含内联测试）。`cargo metadata --locked --no-deps --format-version 1` 与 `cargo tree --locked -p test-perf -e features` 核对开发依赖，普通依赖为空。
- `cargo ub-check test-perf cae-post` 通过 6 和 34 项，其余四库沿用 061 同一源码的 Miri 结果。Rust 1.100.0 工作区测试、两个变更库的 Windows x86_64-pc-windows-msvc 全目标编译和 rustdoc 警告检查通过。开销示例调整后另跑全目标 Clippy、MSRV 和 Windows 编译及 release 实测。未在 Windows 执行或运行远程 CI。
