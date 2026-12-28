# 098 · 物性表单次查询

- 状态：done
- 依赖：097
- 创建 / 更新：2026-12-28 / 2026-12-28

## 范围与验收

增加一次性查询入口，跳过重复查询使用的步长估算。沿用现有二分定位和插值。与完整建表后查询比较结果位模式、长度、坐标、物性值和查询参数的错误顺序，覆盖常量、非等距、极端尺度和跨块输入。用合成表比较不同长度的完整调用开销，复核已有建表和批量路径。

## 验证与评审

- 新增 PropertyTable::value_once，沿用完整校验、端点延拓和插值实现。单次查询不准备等距索引，短值列先归约有限性。[两种节点分布](../benchmark/cae-material/README.md#单次查询)的单查耗时较旧版建表后单查下降 16.8% 至 49.7%。无新增依赖或兼容例外。
- 行为复核后为 15、16、17 项值列补测首错与非有限查询并存。性能复核后改用 compare 交替测量，补充批查逐位核验与失败中止，按未舍入数据计算变化。评审模型与推理强度未知。
- macOS arm64，Rust 1.101.0，仓库根目录执行 cargo test-plan、cargo verify-changed、cargo quality、cargo dependency-audit、cargo test --locked --release -p cae-material 和 cargo ub-check cae-material 通过。Release 与完整 Miri 各通过 32 项单测，Release 另通过文档示例。git diff HEAD --check 通过。
