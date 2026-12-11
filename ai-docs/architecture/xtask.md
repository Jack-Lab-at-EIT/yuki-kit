# 工程工具库 · yuki-xtask

`yuki-xtask` 提供可复用的 Cargo 工作区、子进程与工具供给能力。Panta 的本地质量入口为 `panta-xtask`，自己的 Cargo 别名、校验规则和原生构建集成由 Panta 维护。

## Cargo 工作区契约

| 能力 | `yuki-xtask` | Panta 接入点 |
| --- | --- | --- |
| Cargo 元数据 | 接收显式工作区目录，读取锁定的 Cargo 元数据，解析工作区成员、清单、target 源路径和声明依赖。保留真实包名、重命名、来源、依赖类别、可选性和目标条件 | `crates/panta-xtask/src/layering.rs` 和 `crates/panta-xtask/src/test_scope.rs` 共用一份元数据模型 |
| Rust 分层 | 应用调用方传入的成员、允许边和外部依赖规则。按真实包名检查普通、构建、开发、可选和目标特定依赖，外部禁止规则覆盖未登记的依赖 | `crates/panta-xtask/src/layering.rs` 维护包名、允许边、`yuki-*` → `panta-*` 禁止规则、领域 crate 的 CXX 约束及 native 分层检查。kit 在自身工作区检查迁出的 `yuki-*` 成员 |
| 反向依赖闭包 | 从工作区成员及其声明依赖计算传递消费者，包含起始包，结果顺序稳定 | `crates/panta-xtask/src/test_scope.rs` 拥有变更路径归属、L1/L2 选择、CTest labels、QML/native 影响和 CI 输出 |

成员资格使用 Cargo 包 ID。本地声明依赖通过真实包名和路径匹配工作区成员。增量选测合并完整的锁定解析图，以包 ID 识别经 Cargo patch 解析成本地成员的依赖，保守覆盖 target、build、dev 与可选依赖。无法可靠解析元数据时返回带上下文的错误，由调用者决定中止或扩大范围，防止生成看似成功的空计划。

工作区工具复用 `yuki-platform` 的宿主命名与进程退出语义，使用 `serde_json` 读取 Cargo 元数据。kit 用自己的 `xtask` 执行检查和安装 hooks，Panta 的调用接入见任务 004。

## 跨仓工程工具

| 能力 | kit 的接口 | 消费仓职责 |
| --- | --- | --- |
| 命令执行 | `command::run_named` 透传，`command::output_named` 捕获原始输出；非零退出保留 `Failure` 与退出码 | 组装 `Command`，选择运行目录、环境、透传参数和诊断标签。 |
| 目录安装 | `tools::install_directory_in` 在缓存根内锁定工具、暂存完整目录并发布已标记结果 | 决定制品版本和标识，在安装闭包中选择下载、校验、解包和裁剪方式。 |
| 编译数据库 | `compile_database` 读写 JSON，解析源码路径与编译器路径，支持 `arguments` 和常用的带引号命令形式 | 合并 CMake/CXX 记录，选择仓库自有翻译单元并核对工具链。 |

LLVM 和 Qt 分别由 `llvm`、`qt` feature 启用官方制品目录。默认构建不选择制品。`download` feature 只提供通用下载与 SHA-256 校验；调用方显式选择制品并调用安装。LLVM 解包、Qt 组件和部署方式各自按使用场景确定。 [命令执行](../task/006-command-execution-context.md) · [安装事务](../task/007-tool-install-transaction.md) · [编译数据库](../task/008-compile-database-and-executor.md) · [可选制品供给](../task/009-optional-native-tool-assets.md)

在 kit 根目录显式安装当前宿主的固定制品。命令成功后输出安装根，缓存键由版本、宿主和归档清单组成。库消费者可直接使用 `assets::llvm::install` 或 `assets::qt::install`。

```sh
cargo run --locked -p xtask --features llvm -- assets llvm
cargo run --locked -p xtask --features qt -- assets qt
```

LLVM tar.xz 默认用 `tar`，Windows NSIS 归档需要 7-Zip 提取载荷。Qt 归档默认用 `cmake -E tar`。用 `--extractor <路径>` 显式指定同类解包器。
