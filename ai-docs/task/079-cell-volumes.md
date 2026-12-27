# 079 · 四面体体积计算与分块复测

- 状态：done
- 依赖：[078](078-boundary-costs.md)
- 创建 / 更新：2026-12-28 / 2026-12-28

## 目标与范围

对 [cae-mesh](../architecture/cae-mesh.md#体积与分量种子) 的单元体积计算分项测量，检验校验、行列式、尺度还原和结果写入的开销。限定 volume.rs 和必要的共享几何辅助函数，保留退化、极端尺度、近共面判定及线程额度。不增加依赖或公开接口。

## 实施与验收

以 c801c14 的体积实现为基线。比较合成规则、畸变、近共面单元和尺度变化，逐位核对串行与分块输出、输入顺序、首错位置和诊断。收益不稳定的候选撤回。实测归入网格模块基准。

## 验证与评审

2026-12-28，仓库根目录，macOS arm64，Rust 1.101.0。保留单元内联与零指数快速还原，未改共享几何代码、公开接口、依赖或线程策略。[网格体积基准](../benchmark/cae-mesh/cell-volumes.md)记录分项、完整接口及进程资源，临时驱动和数据在 target/perf079。

cargo test-plan、cargo verify-changed 均退出 0。使用独立 target 目录和仓库 sysroot 执行 `cargo +nightly-2026-11-19 miri test --locked -p cae-mesh --lib volume::tests -- --skip parallel_volumes_keep_cell_order_and_first_error`，10 项通过。大规模多线程用例在原生测试和跨阈值差分中验证，未跑全库 Miri 或其他平台。

两位 gpt-6.1-terra（medium）独立只读复核数值与错误路径、分层与性能方法。确认旧路径在指数为零时乘数为 1，新增测试覆盖阈值两侧、非有限值及三种尺度下近共面方向。基准已区分批次统计与独立进程，并限定适用范围。

最终独立评审由 gpt-6.2-sol（medium）检查完整差异、基线来源、差分驱动和计时记录，复算表项一致，无实现阻塞。按终审意见明确尺度还原只随完整调用对照，未单独计时，前序方法检查已限定整体结果的解释范围。另执行 `cargo test --locked --release -p cae-mesh --lib volume::tests`，11 项通过。索引、链接、差异空白与新增内容检查通过。
