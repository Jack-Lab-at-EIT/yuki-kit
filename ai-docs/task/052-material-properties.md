# 052 · 材料物性计算

- 状态：done
- 依赖：无
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

新增独立的 [`cae-material`](../architecture/cae-material.md)，用于材料曲线计算、热分析和流动分析。只依赖 Rust 标准库，可独立于网格库使用。

## 实施与验收

- 物性表支持常量、分段线性插值、端点延拓和有向积分。
- Cross-WLF 与 Modified Cross 模型 2 共用剪切黏度计算。双域 Modified Tait 提供比容与密度，调用方可选择相变温度处的分支。
- 接入工作区分层、按包选测和 Miri。单位和参数约定见[接口说明](../architecture/cae-material.md)。

## 验证与评审

2026-12-27，macOS arm64，Rust 1.101.0。

- 4,096 组状态与 50 位十进制计算对照，黏度、比容和密度的最大相对误差小于 3 × 10⁻¹⁵，插值和积分与解析值一致。
- `cargo test-plan`、`cargo verify-changed`、`cargo quality`、`cargo ub-check`、`cargo dependency-audit` 和严格文档构建通过。材料库 13 项单元测试、1 项文档测试及 13 项 Miri 测试通过。最低支持版本和 Windows MSVC 交叉编译检查通过。
- 两名代理分别实施物性表与黏度，主代理负责比容和集成。两名代理分查数值与接口，另由独立代理终审。模型与推理强度未知。已修正转变项相消误差，补测非整数相界和压力尺度温度衰减，复审无阻塞。
