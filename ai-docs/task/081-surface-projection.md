# 081 · 三角面场投影与面积计算

- 状态：done
- 依赖：[080](080-weighted-alignment.md)
- 创建 / 更新：2026-12-28 / 2026-12-28

## 目标与范围

在 [cae-mesh](../architecture/cae-mesh.md) 的 surface/weights.rs 中复核三角面积、投影累加及归一化成本，保留有限性、缺测筛选、舍入顺序和诊断。无新增依赖或公开接口。

## 实施与验收

用独立合成曲面对照 c801c14，分别计时权重构造、复用后的单列和多列投影、节点分摊面积、均值及含构造的完整调用。逐位比较输出并核对孤立点、缺测、退化面和极端尺度。收益不稳定的候选撤回。实测记录归入网格模块基准。

## 验证与评审

2026-12-28，仓库根目录，macOS arm64、Rust 1.101.0。保留同指数乘积复用及同面分摊检查合并。撤回仅比较面积相等、替换缺测扫描和改写均值的试验。分项、完整调用、资源和稀疏输入回退见[网格投影基准](../benchmark/cae-mesh/surface-projection.md)。临时驱动和日志在 target/perf081。

cargo test-plan、cargo verify-changed、cargo test --release --locked -p cae-mesh --lib surface::weights 退出 0。使用独立 target 目录和仓库 sysroot 执行 `cargo +nightly-2026-11-19 miri test --locked -p cae-mesh --lib surface::weights`，16 项通过。未跑全库 Miri，未测其他平台。

两位 gpt-6.1-terra（medium）只读复核数值、错误路径和测试，以及分层和计时方法。按反馈补充次正规因子试例和驱动列数断言。最终代码重跑受影响测试、Release、定向 Miri 和 1400 组基线差分，均通过。

gpt-6.2-sol（medium）独立终审核对完整差异、指数与除数、首错、基线副本及验证日志，从五轮记录复算 49 项计时并核对两组进程资源，未发现阻塞项。索引、链接、差异空白与新增内容复查通过。
