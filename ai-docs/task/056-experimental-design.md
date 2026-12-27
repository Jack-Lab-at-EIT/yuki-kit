# 056 · 试验设计矩阵与 CI 按包检查

- 状态：done
- 依赖：无
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

参数扫描需要在任何响应产生前生成设计点。新增独立的 [cae-doe](../architecture/cae-doe.md)，让仅枚举试验组合的调用方无需编译拟合库。按[分层规范](../standards/layering.md)只用标准库，接入选测、分层和 Miri。

同时优化 [CI](../standards/ci.md)，复用上游 CiPolicy 限定 Miri 范围。测量逐行生成开销，优化全因子批量生成。

## 实施与验收

- [x] 仅运行受影响库的 Miri，工具包跳过，公共输入和强制全量覆盖全部库，拒绝非法选择。
- [x] 验证批量与逐行输出一致、错误不改写并记录[优化基准](../benchmark/cae-doe/README.md)。
- [x] 全因子支持不同水平数，面心中心复合与 Box–Behnken 验证点集、顺序与重复中心点。
- [x] 按行随机访问并复用输出，拒绝无效维度、计数溢出、越界和错误长度，失败不改写。
- [x] 同步文档、工作区和检查入口，完成验证与独立评审。

## 验证与评审

2026-12-27，在仓库根目录、macOS arm64、Rust 1.101.0 下执行。以下通过项退出码均为 0。

| 检查 | 结果 |
| --- | --- |
| `cargo test-plan`、`cargo verify-changed`、`cargo quality` | 全工作区通过。新库 8 个单元测试和 1 个文档测试通过 |
| `cargo metadata --locked --no-deps --format-version 1`、`cargo tree --locked -p cae-doe -e features` | 无依赖和新增 feature |
| `cargo +1.100.0 test --locked -p cae-doe`、`cargo check --locked -p cae-doe --tests --target x86_64-pc-windows-msvc` | 最低版本测试通过。Windows 仅交叉编译检查，未运行 |
| `cargo dependency-audit`、`cargo coverage` | 获准访问公告库锁后四项审计通过。行覆盖率 cae-doe 92.6%，工作区 92.4% |
| `actionlint .github/workflows/*.yml`、本地执行 Miri 步骤 | 工作流静态检查通过。工具包和设计库混合仅运行设计库。Bash 3.2 下空数组的算术检查曾继续全量执行，改为显式退出后返回 1。未运行远程 Actions |
| `cargo ub-check cae-doe cae-fit cae-doe` | 固定 nightly-2026-11-19，仅两库各运行一次，8 和 13 项均通过 |
| `cargo ub-check` | 五库共 129 项通过 |
| 本地合成数据联检 | 面心中心复合取 2 至 9 因子，Box–Behnken 取 3 至 5 因子，中心点各取 1、3、7。水平映射到 −1、0、1 后用 `cae-fit` 展开，以列号的余弦为系数生成响应。相对秩阈值 1e−12，33 组均满秩，恢复系数最大绝对误差 7.33e−15 |

初版数学与接口、分层与选测、独立终审均通过。扩展后由实施子代理补充 CLI 测试，两位分领域代理复查数学与性能、CI 与文档。已更新测试数、基准措辞并实测多包去重。扩展后独立终审覆盖 22 个文件，无新增发现。子代理模型与推理强度未知。无旧接口或依赖需要清理，消费方映射与实际运行未验证。
