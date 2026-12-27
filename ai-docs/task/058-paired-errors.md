# 058 · 配对标量误差统计

- 状态：done
- 依赖：[057](057-cae-performance.md)
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

[cae-post](../architecture/cae-post.md) 新增 `src/metrics.rs`，比较同单位、已配对的两列标量。以等权样本计算 MAE、RMSE、最大绝对误差和首个峰值下标。复用库内补偿求和，无新依赖。配对、缺失值处理和验收标准由调用方指定。

## 实施与验收

- [x] 验证等值、并列峰值、极端量级、空列、错长、非有限和减法溢出。
- [x] 对照独立高精度结果，验证已有对齐行为与选测计划。
- [x] 同步入口、架构与工作区验证，完成分领域与独立评审。

## 验证与评审

2026-12-27，仓库根目录，macOS arm64，Rust 1.101.0。通过项退出码均为 0。

- `cargo test-plan`、`cargo verify-changed`、`cargo test-plan --ci` 通过。九个变更文件仅选中 cae-post，Miri 同样只选该库。
- `cargo +1.100.0 test --locked -p cae-post`、`cargo doc --locked --no-deps -p cae-post`、`cargo check --locked --target x86_64-pc-windows-msvc -p cae-post --all-targets` 和 `cargo dependency-audit` 通过。Windows 仅交叉编译，未运行远程 CI 或消费方。
- `cargo quality`、`cargo ub-check cae-post`、`cargo coverage` 通过。nightly-2026-11-19 下 22 项 Miri 测试通过，cae-post 行覆盖率 94.1%，工作区 92.7%。
- 本地 release 库对照 Python Decimal 100 位精度。固定种子 58，2,400 组合成数据，每组从 1、2、3、7、31、127 行中选取，二进制指数覆盖 −1074 到 1022。MAE 与 RMSE 相对高精度结果舍入到 f64 后的最大距离均为 1 ULP。峰值和首行号与逐项 f64 求差一致。
- 数值与测试、接口与集成两位代理独立只读检查。数值评审发现近常量样本的 RMSE 可比 MAE 小 1 ULP，Rust 复现后按均值不等式限制输出，补回归测试并重跑高精度对照。求和器移到库私有作用域，移除原模块定义，无新增依赖和兼容路径。子代理模型、推理强度未知。
- 独立终审核对修复后的九个文件及验证记录，无新增问题。仓内链接与差异空白检查通过。
