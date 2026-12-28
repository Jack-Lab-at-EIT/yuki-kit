# 073 · 逐库性能机会复查

- 状态：done
- 依赖：[072](072-workspace-sweep.md)
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

按[架构分工](../architecture/README.md)检查七个 crate。以 4973953 为基线，按[性能指南](../standards/performance.md)区分实测热点、静态推断和已撤回的候选。只使用本仓库和合成输入，不变更接口、数值语义、错误顺序或调用方线程预算。

对 cae-doe 三水平正交表平衡检查、cae-post 端点分位数做实现对照。仅在正确性与完整调用收益可复验时保留实现和回归测试，更新相应基准与架构。

## 实施与验收

- [x] 各库给出具体触发条件、限制和复测建议。
- [x] 对优先候选做对照，检查输出与回退风险。
- [x] 核对记录、分领域检查和独立终审。

## 验证与评审

2026-12-27，macOS arm64，Rust 1.101.0。七个 crate 分别由独立子代理检查，cae-doe 代理随后负责该库实施，主代理实施 cae-post。模型与推理强度未知。临时对照位于忽略目录 target/verify073。

### 已验证的改动

- cae-doe 对三水平表按非零水平打包，二水平复用交集计数。729 × 32 的生成与平衡检查中位耗时下降 90.8%。二水平 4,096 × 64 的同项中位数增加 1.1%，五轮中四轮更快，未确认稳定变化。详见[正交表基准](../benchmark/cae-doe/README.md#三水平正交表平衡检查)。
- cae-post 对仅含端点的分位数请求直接归约全序键。1,048,576 个乱序样本取两端点的中位耗时下降 74.5%，少分配 8 MiB。普通分位数和有序样本未见稳定改善。详见[端点分位数](../benchmark/cae-post/README.md#端点分位数)。
- 保留原有通用路径处理混合水平、位表超限、分配失败和一般概率，不增加依赖或公开接口。两库均未测进程峰值内存。

### 待测方向

以下仅由代码和已有基准推断，未实现或计入本轮收益。

| 库 | 触发条件与候选 | 对照及约束 |
| --- | --- | --- |
| cae-fit | [group_order](../../crates/cae-fit/src/diagnostics.rs) 遇乱序稀疏组号会排序。试验高位分桶稳定散射，未排好序时回退。 | 32,768 行比较等距、随机和簇集组号，覆盖 usize 极值。核对组内行序、首错与完整失拟检验。 |
| cae-mesh | [average_to_points](../../crates/cae-mesh/src/surface/weights.rs) 对全缺测字段仍分配逐点累加器。可先测无贡献时直接返回 NaN 向量。 | 在体网格和紧凑表面分别测零、99% 和全部缺测，核对长度错误、相消、孤立点、峰值与完整调用。 |
| cae-material | [integrate_segments](../../crates/cae-material/src/table.rs) 在无等距缓存且短跨段时仍全表定位上界。可先查起点之后的局部窗口。 | 用交替 8 和 2 的步长覆盖短跨段及全表、反向、节点相邻浮点，保留补偿次序，对照等距表。 |
| cae-post | [非等距直方图](../../crates/cae-post/src/distribution.rs) 在样本远多于箱数时可试小型目录缩小二分范围。 | 连同建表成本比较平方、几何及集中边界。核对末箱、首错和分配回退。 |
| test-perf | [作用域计时](https://github.com/Jack-Lab-at-EIT/yuki-kit/blob/79cdf14d4014fb624a27323c72643fa65d5a6140/crates/test-perf/src/lib.rs) 高频短操作主要受读钟限制。已有 batch 适合测批均值。 | 需要逐次尾延迟时保留逐次测量。未发现新的通用改动理由。 |
| xtask | [CI 选测](../../crates/xtask/src/ci_test.rs) 已复用依赖图，[上轮测量](072-workspace-sweep.md)显示主要成本在进程启动和元数据。 | 如需减少重复启动，先测完整作业，保留独立报错、步骤顺序与平台条件。本轮不改 CI。 |

### 集成与复核

- `cargo test-plan`、`cargo verify-changed`、`cargo quality` 通过。依赖审计首次无法写入公告库锁，允许写锁后 `cargo dependency-audit` 四项通过。分别运行 `cargo ub-check cae-doe` 和 `cargo ub-check cae-post`，Miri 通过 32 和 48 项。
- 两库通过 `cargo +1.100.0 test --locked` 与 `cargo check --locked --target x86_64-pc-windows-msvc --all-targets`，均用 -p 指定包。未运行 Windows 实机测试或远程 CI。
- 分领域只读检查覆盖位组尾部、32/64 位范围、全序与首错、测试及性能数据。未注入分配失败。证据复核后将差分输入说明改为“空概率列”。停下构建和 Miri 另测五轮，二水平大表中位数及全零表 P95 的上升均未复现。
- 独立终审覆盖九个文件，复算追加五轮基准并核对 80 项 Miri 日志，无新增阻断问题。最终选测、差异空白和相对链接检查通过。
