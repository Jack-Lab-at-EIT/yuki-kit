# 任务索引

下表记录 kit 的实施和验收。

| 编号 | 任务 | 状态 | 依赖 |
| --- | --- | --- | --- |
| 001 | [建立工作区并迁入平台库](task/001-workspace-and-platform.md) | done | 无 |
| 002 | [验证平台库接入与版本策略](task/002-platform-integration.md) | done | 001 |
| 003 | [建立 yuki-xtask 工程工具库](task/003-yuki-xtask.md) | done | 001 |
| 004 | [验证 yuki-xtask 接入](task/004-xtask-integration.md) | done | 002、003 |
| 005 | [统一 Windows 依赖版本](task/005-windows-dependency-alignment.md) | done | 001 |
| 006 | [共享命令执行与诊断](task/006-command-execution-context.md) | done | 003 |
| 007 | [可复用的工具安装事务](task/007-tool-install-transaction.md) | done | 003 |
| 008 | [编译数据库与有界后台执行器](task/008-compile-database-and-executor.md) | done | 001、003 |
| 009 | [可选 LLVM 与 Qt 制品供给](task/009-optional-native-tool-assets.md) | done | 007 |
| 010 | [对齐通用工程规范](task/010-port-engineering-standards.md) | done | 001 |
| 011 | [依赖版本与性能复核](task/011-dependency-and-performance-review.md) | done | 005、006、007、008 |
| 012 | [有界执行器短时空闲复用](task/012-executor-idle-reuse.md) | done | 008、011 |
| 013 | [统一评审流程与优化共享库](task/013-kit-review-and-reuse.md) | done | 012 |
| 014 | [实现 cae-mesh 与通用原语](task/014-cae-mesh-and-shared-primitives.md) | done | 013 |
| 015 | [优化 CI 与每周诊断](task/015-weekly-diagnostics.md) | done | 014 |
| 016 | [体检修复与网格性能优化](task/016-health-cleanup.md) | done | 015 |
| 017 | [网格借用输入与选测路径容错](task/017-mesh-consumers.md) | done | 016 |
| 018 | [截面容差位图与共享测试迁移](task/018-section-memory.md) | done | 017 |
| 019 | [同步独立评审与委派规范](task/019-review-routing.md) | done | — |
| 020 | [批量质量计算保留数值越界单元编号](task/020-quality-cell.md) | done | 017 |
| 021 | [补充进程和文件校验测试](task/021-shared-tests.md) | done | 018 |
| 022 | [分层 CI 与共享 Actions](task/022-layered-ci.md) | done | 018、021 |
| 023 | [Native 分层选测](task/023-native-test-scope.md) | done | 022 |
| 024 | [预算等待、选测快照与安装事务](task/024-budget-snapshot-install.md) | done | 007、023 |
| 025 | [离线 Agent 运行时](task/025-agent-core.md) | done | 022 |
| 026 | [无竞争预算申请与执行器完成回执](task/026-platform-budget-completion.md) | done | 012、024 |
| 027 | [验证范围与依赖升降级清单](task/027-validation-consumers.md) | done | 024、025 |
| 028 | [平台文件事务、测试目录与读取边界](task/028-platform-io.md) | done | 027 |
| 029 | [目录恢复、CTest 分层运行与编译数据库合并](task/029-xtask-recovery.md) | done | 027 |
| 030 | [补齐四库接入和离线 Agent 验收说明](task/030-agent-consumers.md) | done | 027 |
| 031 | [Agent Responses 纯协议适配](task/031-agent-responses-codec.md) | done | 025 |
| 032 | [系统凭据管理](task/032-system-credentials.md) | done | 031 |
| 033 | [按厂商组织 Agent 协议](task/033-agent-providers.md) | done | 032 |
| 034 | [会话前缀、缓存统计与模型推理强度](task/034-agent-context.md) | done | 033 |
| 035 | [系统凭据的构建和打包成本](task/035-credential-costs.md) | done | 034 |
| 036 | [会话窗口与自动压缩](task/036-agent-compaction.md) | done | 034 |
| 037 | [四面体面连通与多源路径](task/037-tet-paths.md) | done | 017 |
| 038 | [Git 依赖版本变更选测](task/038-git-dependency-scope.md) | done | 017 |
| 039 | [区分历史预算裁剪与摘要压缩](task/039-history-budget.md) | done | 036 |
| 040 | [可取消建图与复用邻接判连通](task/040-mesh-cancellation.md) | done | 037 |
| 041 | [分块读取的读后取消契约](task/041-read-cancellation.md) | done | 无 |
| 042 | [清理共享库中的产品专属信息](task/042-public-boundaries.md) | done | 无 |
| 043 | [原生构建互斥与增量检查](task/043-native-verification.md) | done | 008 |
| 044 | [复用上游通用库](task/044-upstream-kit.md) | done | 043 |
| 045 | [网格质量、路径与面配对优化](task/045-mesh-performance.md) | done | 040 |
| 046 | [同步上游 Windows 诊断测试修订](task/046-sync-upstream.md) | done | 044 |
| 047 | [升级 Rust 与上游选测接口](task/047-sync-rust-and-ci.md) | done | 046 |
| 048 | [提取三角面邻接与外表面来源](task/048-surface-topology.md) | done | 045 |
| 049 | [网格库全量评审与优化](task/049-mesh-review.md) | done | 048 |
| 050 | [提取曲面场加权、四面体体积和连通分量种子](task/050-mesh-fields-and-components.md) | done | 049 |
| 051 | [网格场与连通分量优化](task/051-mesh-fields-review.md) | done | 050 |
| 052 | [材料物性计算](task/052-material-properties.md) | done | 无 |
| 053 | [材料物性计算评审与优化](task/053-material-review.md) | done | 052 |
| 054 | [CAE 结果后处理](task/054-postprocessing.md) | done | 无 |
| 055 | [最小二乘与二次响应面](task/055-least-squares.md) | done | 无 |
| 056 | [试验设计矩阵与 CI 按包检查](task/056-experimental-design.md) | done | 无 |
| 057 | [CAE 热点性能优化](task/057-cae-performance.md) | done | 056 |
| 058 | [配对标量误差统计](task/058-paired-errors.md) | done | 057 |
| 059 | [后处理误差统计性能与结构复核](task/059-post-metrics-review.md) | done | 058 |
| 060 | [多目标、试验分析与统计计算](task/060-doe-statistics.md) | done | 059 |
| 061 | [五库性能复核](task/061-cae-hotpaths.md) | done | 060 |
| 062 | [作用域计时与五库性能测试](task/062-test-perf.md) | done | 061 |
| 063 | [三目标分层检索优化](task/063-pareto-three-objectives.md) | done | 062 |
| 064 | [网格路径建图与并行质量汇总](task/064-mesh-paths.md) | done | 063 |
| 065 | [工作区并行计算检查](task/065-thread-budgets.md) | done | 064 |
| 066 | [按工作量和内存分配线程](task/066-adaptive-threads.md) | done | 065 |
| 067 | [交叉验证与直方图性能复测](task/067-fold-histogram.md) | done | 066 |
| 068 | [分模块计算热点优化](task/068-module-hotspots.md) | done | 067 |
| 069 | [曲线建表与同轴采样优化](task/069-curve-validation.md) | done | 068 |
| 070 | [错位曲线与公共前缀](task/070-curve-prefix.md) | done | 069 |
| 071 | [多模块热点复测](task/071-hotspot-sweep.md) | done | 070 |
| 072 | [全工作区逐库性能复核](task/072-workspace-sweep.md) | done | 071 |
| 073 | [逐库性能机会复查](task/073-crate-audit.md) | done | 072 |
| 074 | [稀疏输入与区间查找复测](task/074-sparse-lookups.md) | done | 073 |
| 075 | [多库热点并行复测](task/075-parallel-audit.md) | done | 074 |
| 076 | [插值与几何计算性能复核](task/076-geometry-kernels.md) | done | 075 |
| 077 | [批量计算与工作空间复用](task/077-batch-reuse.md) | done | 076 |
| 078 | [四面体外边界分项计时](task/078-boundary-costs.md) | done | 077 |
| 079 | [四面体体积计算与分块复测](task/079-cell-volumes.md) | done | 078 |
| 080 | [加权相似拟合与残差输出](task/080-weighted-alignment.md) | done | 079 |
| 081 | [三角面场投影与面积计算](task/081-surface-projection.md) | done | 080 |
| 082 | [加权点云扫描](task/082-weighted-scan.md) | done | 080 |
| 083 | [体积单元校验](task/083-volume-checks.md) | done | 079 |
| 084 | [外边界输出成本](task/084-exterior-output.md) | done | 078 |
| 085 | [面场构造与投影](task/085-projection-cost.md) | done | 081 |
| 086 | [单调表定位与校验](task/086-table-cost.md) | done | 077 |
| 087 | [小型设计与重复拟合](task/087-design-cost.md) | done | 077 |
| 088 | [加权拟合、体积与材料表查询](task/088-cae-hot-loops.md) | done | 082, 083, 086 |
| 089 | [网格采样、物性表构造与拟合复测](task/089-cae-sampling.md) | done | 088 |
| 090 | [上游计时、平台工具与按需 Miri](task/090-upstream-perf.md) | done | 089 |
| 091 | [按宿主合并质量作业并复核拟合与截面](task/091-group-quality.md) | done | 090 |
| 092 | [缩短 Miri 快速检查](task/092-quick-miri.md) | done | 091 |
| 093 | [截面交点共享与拟合残差复核](task/093-section-ownership.md) | done | 092 |
| 094 | [带标签单元截面复测](task/094-tagged-section.md) | done | 093 |
| 095 | [相似拟合的矩累加与残差](task/095-alignment-moments.md) | done | 094 |
| 096 | [拟合归约开销复核](task/096-alignment-reductions.md) | done | 095 |
| 097 | [精简任务验收记录](task/097-task-review-notes.md) | done | 096 |
| 098 | [物性表单次查询](task/098-table-single-query.md) | done | 097 |
| 099 | [有序表单查与计算内核复测](task/099-cae-query-kernels.md) | done | 098 |
| 100 | [F 分布逆分位求值](task/100-fisher-quantiles.md) | done | 099 |
| 101 | [相似变换、单次插值和面场投影](task/101-fit-lookup-projection.md) | done | 100 |
| 102 | [复用三角面积并加速缺测列](task/102-surface-area-reuse.md) | done | 101 |
| 103 | [短表查询与串行对齐](task/103-compact-kernels.md) | done | 102 |
| 104 | [加权对齐的分块计算与批量输出](task/104-alignment-batches.md) | done | 103 |
| 105 | [并行拟合调度与短表查询](task/105-bounded-work.md) | done | 104 |
| 106 | [加权拟合吞吐与短表定位](task/106-alignment-throughput.md) | done | 105 |
| 107 | [并行拟合延迟与短表查询](task/107-alignment-scheduling.md) | done | 106 |
| 108 | [全因子试验的水平值生成](task/108-factorial-values.md) | done | 107 |
| 109 | [查询与拟合延迟复测](task/109-kernel-latency.md) | done | 108 |
| 110 | [正权重扫描和短表查询](task/110-weighted-scan.md) | done | 109 |
| 111 | [拟合调度和残差输出](task/111-alignment-dispatch.md) | done | 110 |
| 112 | [独立拟合调度与短表查询](task/112-fit-scheduling.md) | done | 111 |
| 113 | [残差输出与批量查表](task/113-residual-table-batches.md) | done | 112 |
| 114 | [插值定位、权重扫描与残差输出](task/114-regular-intervals.md) | done | 113 |
| 115 | [短表、材料模型、几何与拟合性能](task/115-cae-kernels.md) | done | 114 |
| 116 | [小批量拟合、常规体积和短表查询](task/116-compact-cae.md) | done | 115 |
| 117 | [并行拟合归约复测](task/117-parallel-reduction.md) | done | 116 |

## 状态

- `draft` · 方案尚在起草。
- `planned` · 已登记实施范围，等待启动或前置任务。
- `in-progress` · 正在实施或验收。
- `blocked` · 任务文件记录具体阻塞和解除条件。
- `done` · 必需验收有实际记录。

新任务使用[模板](task/_template.md)，选取下一个未使用的三位编号。每个任务一个文件，状态与本索引同步。
