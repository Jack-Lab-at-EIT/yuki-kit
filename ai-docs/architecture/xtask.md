# 工程工具库 · yuki-xtask

`yuki-xtask` 是共享工程库。Aoidos 把 Cargo 元数据、分层规则执行、选测、子进程、工具安装和诊断放入 `aoidos-xtask`，由各仓的本地 `xtask` 提供命令和策略。Panta 已有对应的本地入口 `panta-tests`，由 `.cargo/config.toml` 暴露 Cargo 命令。首版将分层与选测共用的 Cargo 工作区逻辑提到 kit，由现有 `panta-tests` 接入。 [Aoidos 模块契约](https://github.com/Aoidos-Games/aoidos-kit/blob/edb53237fc60f67ba0da9379fedc6a7263407fe6/ai-docs/architecture/xtask.md) · [Aoidos 本地入口](https://github.com/Aoidos-Games/aoidos-kit/blob/edb53237fc60f67ba0da9379fedc6a7263407fe6/crates/xtask/src/main.rs) · [Panta 质量命令入口](https://github.com/Jack-Lab-at-EIT/panta/blob/39b7c40e396db4f4a635a0870ca8685f4d44e3b1/tests/src/main.rs)

## 首版契约

| 能力 | `yuki-xtask` | Panta 接入点 |
| --- | --- | --- |
| Cargo 元数据 | 接收显式工作区目录，读取锁定的 Cargo 元数据，解析工作区成员、清单、target 源路径和声明依赖。保留真实包名、重命名、来源、依赖类别、可选性和目标条件 | `tests/src/layering.rs` 和 `tests/src/test_scope.rs` 共用一份元数据模型 |
| Rust 分层 | 应用调用方传入的成员、允许边和外部依赖规则。按真实包名检查普通、构建、开发、可选和目标特定依赖，外部禁止规则覆盖未登记的依赖 | `tests/src/layering.rs` 维护包名、允许边、`yuki-*` → `panta-*` 禁止规则、领域 crate 的 CXX 约束及 native 分层检查。kit 在自身工作区检查迁出的 `yuki-*` 成员 |
| 反向依赖闭包 | 从工作区成员及其声明依赖计算传递消费者，包含起始包，结果顺序稳定 | `tests/src/test_scope.rs` 拥有变更路径归属、L1/L2 选择、CTest labels、QML/native 影响和 CI 输出 |

成员资格使用 Cargo 包 ID。本地声明依赖通过真实包名和路径匹配工作区成员。增量选测合并完整的锁定解析图，以包 ID 识别经 Cargo patch 解析成本地成员的依赖，保守覆盖 target、build、dev 与可选依赖。无法可靠解析元数据时返回带上下文的错误，由调用者决定中止或扩大范围，防止生成看似成功的空计划。

工作区工具复用 `yuki-platform` 的宿主命名与进程退出语义，使用 `serde_json` 读取 Cargo 元数据。kit 用自己的 `xtask` 执行检查和安装 hooks，Panta 的调用接入见任务 004。

## panta-build 与后续提取点

`panta-build` 为 Panta 的 launcher、FFI 构建脚本和质量 runner 提供托管工具与 native 构建支持。工具版本及制品表、缓存布局、LLVM/CMake/Ninja 和 Windows 解包策略、FFI staticlib 定位、编译数据库和运行环境归 Panta。Panta 的 CMake、CTest、QML 与选测规则也由自己的入口装配。 [Panta 构建库门面](https://github.com/Jack-Lab-at-EIT/panta/blob/39b7c40e396db4f4a635a0870ca8685f4d44e3b1/crates/panta-build/src/lib.rs)

| Aoidos 能力 | 可进一步核对的 Panta 来源 | 提取条件 |
| --- | --- | --- |
| `command`、`paths` | `tests/src/command.rs` 的执行、静默扫描和诊断 | 调用方可传入目录、环境和命令。Panta 的 Cargo profile、`--target-dir` 与透传边界由入口处理 |
| `tools` | `crates/panta-build/src/install.rs` 的安装锁和暂存发布，`tests/src/command.rs` 的 Cargo 工具安装调用 | 有独立使用场景时，先验证锁身份、并发安装、中断恢复和失败后的有效状态，再提取事务。工具版本、制品下载和平台安装策略由调用方传入 |
| `diagnostics`、`hooks` | Panta 的 Miri、审计、覆盖率和 Git hooks | 出现共享入口后再抽通用编排。工具版本、覆盖率统计口径、签入的 hooks 与 native 运行策略由各仓决定 |

以上候选各自按契约验证，首版实施范围见[任务 003](../task/003-yuki-xtask.md)，Panta 优化见[任务 004](../task/004-panta-xtask-integration.md)。 [Aoidos 提取任务](https://github.com/Aoidos-Games/aoidos-kit/blob/edb53237fc60f67ba0da9379fedc6a7263407fe6/ai-docs/task/004-reusable-xtask-and-platform-primitives.md)
