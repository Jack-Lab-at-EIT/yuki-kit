# 057 · CAE 热点性能优化

- 状态：done
- 依赖：[056](056-experimental-design.md)
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

对[五个独立算法库](../architecture/README.md)分别测量热点并优化。保持公开接口、数学定义、数值精度和失败契约。按库划分源码、测试和[基准记录](../benchmark/README.md)。基线为 056 集成版，既有四库同 e798b44。

## 实施与验收

- [x] 逐库对照优化前后的合成输入，保留有实测依据的调整，记录限制。
- [x] 检查边界和错误语义，运行工作区验证并独立评审。

## 验证与评审

2026-12-27，仓库根目录、macOS arm64、Rust 1.101.0。通过项退出码均为 0。

| 库 | 对照及裁定 |
| --- | --- |
| [试验设计](../benchmark/cae-doe/README.md) | 按块填充响应面设计。面心中心复合 2 至 8 因子、Box–Behnken 3 至 5 因子，中心点分别为 1、3、11，枚举 170,929 个连续区间，全部与基线一致 |
| [拟合](../benchmark/cae-fit/README.md) | 成对投影与反射。1,500 组输出逐字节一致并核对独立 SVD。记录了未修改路径的波动 |
| [材料](../benchmark/cae-material/README.md) | 内联校验与黏度求值，端点直接返回，分离常量积分。撤回变慢的多段累加试验 |
| [网格](../benchmark/cae-mesh/README.md) | 三节点面键固定比较。21 组外边界与基线一致 |
| [后处理](../benchmark/cae-post/README.md) | 归一化补偿求和，Fit 缓存增加 72 字节。10,000 组拟合与残差逐位一致。未保留影响常规应力计算的方案 |

- `cargo test-plan`、`cargo verify-changed`、`cargo quality`、`cargo dependency-audit`、`cargo coverage` 通过。工作区行覆盖率 92.6%，五库分别为 94.0%、97.5%、96.6%、95.0%、94.0%。
- `cargo +1.100.0 test --locked --workspace --exclude xtask` 和 `cargo check --locked --workspace --exclude xtask --all-targets --target x86_64-pc-windows-msvc` 通过。Windows 仅编译检查。未运行远程 CI 或消费方应用。
- `cargo ub-check cae-mesh` 与 `cargo ub-check cae-doe cae-fit cae-material cae-post` 使用 nightly-2026-11-19，覆盖五库 136 个单元测试，全部通过。
- 三个实施代理分别负责拟合、网格和后处理。两位独立只读代理核对数值及错误路径、结构与索引，未发现需修复问题。补入试验设计三轮基准。独立终审覆盖全部 36 个文件，核对选测、接口、错误契约及基准和验证记录，未发现新增问题。子代理模型和推理强度未知。未增加依赖、兼容路径或遗留实现。
