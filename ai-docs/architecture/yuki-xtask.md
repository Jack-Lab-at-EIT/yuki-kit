# 工程工具库 · yuki-xtask

`yuki-xtask` 提供可复用的 Cargo 工作区、子进程与工具供给能力。调用方维护自己的 Cargo 别名、校验规则和原生构建集成。

## Cargo 工作区契约

| 能力 | `yuki-xtask` |
| --- | --- |
| Cargo 元数据 | 接收显式工作区目录，读取锁定的 Cargo 元数据，解析工作区成员、清单、target 源路径和声明依赖。保留真实包名、重命名、来源、依赖类别、可选性和目标条件 |
| Rust 分层 | 应用调用方传入的成员、允许边和外部依赖规则。按真实包名检查普通、构建、开发、可选和目标特定依赖，外部禁止规则覆盖未登记的依赖 |
| 反向依赖闭包 | 从工作区成员及其声明依赖计算传递消费者，包含起始包，结果顺序稳定 |

`test_scope::split_l1_l2` 根据反向依赖图拆出直接包与其余传递消费者。两者互斥，`ChangePlan::packages` 保留并集。CI 的空输入、强制全量和无法分类路径使 L1 为空，L2 包含所有成员。`write_ci_plan` 使用锁定图，`write_github_outputs` 和 `to_json` 可输出计划。按包执行用 `run_clippy_locked`、`run_rust_tests_locked`，由调用方指定需要追加全 feature 验证的包。

`test_scope::with_prepared_changes` 在一次调用中收集 Git 路径、读取一次 `cargo metadata --locked --all-features`，将 `PreparedChanges` 借给各选择器。已有这些输入时可直接用 `PreparedChanges::new`。分层检查可借用同一份成员和解析图。`PathIndex::owners` 分别返回精确匹配 target 的全部包名和最深目录所属包名，选测按原规则合并，其他调用方自行决定优先级。下次调用重新采集。

Git 变更路径用 `test_scope::parse_git_paths` 分隔 NUL 字节。非 UTF-8 条目映射为 `NON_UTF8_PATH`，保留其他路径并触发全量选测。Git 命令失败仍返回错误。

成员资格使用 Cargo 包 ID。本地声明依赖通过真实包名和路径匹配工作区成员。增量选测合并完整的锁定解析图，以包 ID 识别经 Cargo patch 解析成本地成员的依赖，保守覆盖 target、build、dev 与可选依赖。无法可靠解析元数据时返回带上下文的错误，由调用者决定中止或扩大范围，防止生成看似成功的空计划。

工作区工具复用 `yuki-platform` 的宿主命名与进程退出语义，使用 `serde_json` 读取 Cargo 元数据。kit 用自己的 `xtask` 执行检查和安装 hooks。

## 跨仓工程工具

| 能力 | kit 的接口 | 消费仓职责 |
| --- | --- | --- |
| 命令执行 | `command::run_named` 透传，`command::output_named` 捕获原始输出；非零退出保留 `Failure` 与退出码 | 组装 `Command`，选择运行目录、环境、透传参数和诊断标签。 |
| 文件集替换 | `directory::replace_directory_with_files` 按父目录锁定写者，暂存、备份并切换整个目录。切换失败尝试回退，恢复失败报告备份路径 | 提供单层文件集合，保持父目录及祖先稳定，保留 `.yuki-xtask-locks` 与 `.yuki-download-locks` 两个锁目录。读者可能观察到两次重命名之间的间隙。 |
| 目录安装 | `tools::install_directory_in` 在缓存根内锁定工具、暂存完整目录并发布已标记结果 | 决定制品版本和标识，在安装闭包中选择下载、校验、解包和裁剪方式。 |
| 编译数据库 | `compile_database` 读写 JSON，解析源码路径与编译器路径，支持 `arguments` 和常用的带引号命令形式 | 合并 CMake/CXX 记录，选择仓库自有翻译单元并核对工具链。 |

LLVM 和 Qt 分别由 `llvm`、`qt` feature 启用官方制品目录。默认构建不选择制品。`download` feature 只提供通用下载与 SHA-256 校验；调用方显式选择制品并调用安装。LLVM 解包、Qt 组件和部署方式各自按使用场景确定。 [命令执行](../task/006-command-execution-context.md) · [安装事务](../task/007-tool-install-transaction.md) · [编译数据库](../task/008-compile-database-and-executor.md) · [可选制品供给](../task/009-optional-native-tool-assets.md)

默认布局使用 `tools::install_directory_checked_in` 检查缓存内容。已有布局可用 `install_directory_checked_at` 指定可信的工具根和锁根，分别按 `name/identity` 和 `name.lock` 寻址。所有写者须共用同一把锁和校验规则。仅当 `.complete` 内容等于制品标识且只读校验通过时才无锁返回。未命中先持锁复查，暂存内容通过校验后才写标记并替换旧目录。锁目录与各工具子目录须保持隔离。

下载先校验已有文件，未命中时在目标父目录的 `.yuki-download-locks/` 下按文件名加锁，持锁后复查。等待和下载共用超时预算。校验成功才替换目标，失败清理暂存。锁文件长期保留，避免竞争者锁住不同的文件。此目录名为保留名，不能用于新下载的文件。

## 诊断与验证

[`diagnostics`](../../crates/yuki-xtask/src/diagnostics.rs) 调度 Miri、依赖审计和覆盖率。覆盖率按生产入口与文件路径排除独立测试及构建入口，内联测试计入。共享源码只计一次，优先归属最深成员目录，外置入口按元数据中的首个声明者归属。缺失、矛盾或溢出的计数会中止汇总，保留上次有效摘要。

库测试运行 `cargo test --locked -p yuki-xtask --all-features`。工作区命令、hooks 和制品安装参数由 [xtask](xtask.md) 定义。

## Native 分层选测

可选 feature `native-test-scope` 独立于 Qt 下载与工具链安装。产品从配置后的构建图导出 UTF-8 TSV，每行分别为 `module 名称`、`edge 提供方 消费方` 或 `test 模块 组名`，字段以单个制表符分隔。产品负责完整性、运行时边和测试组到执行器的映射。每个模块至少关联一个组。组名必须唯一标识一组可独立执行的测试，多模块可共享同组。

`native_test_scope::Graph::select` 将生产输入及测试专用输入映射到 L1，生产输入的消费者和跨域下游输入及其消费者映射到 L2。测试专用输入不传播，重复组优先放入 L1。清单不合法或输入未知时调用方应全量回退或明确失败。空输入返回空计划，空 diff 的策略由产品决定。

`Selection::from_manifest` 接收 TSV 与包含 `direct`、`tests_only`、`downstream` 数组的 JSON 对象。三组全空输入无效。将计划结果传给 `native_test_scope::run`，仅计划错误可通过 `Runner::fallback` 选择全量回退。有效计划的空层跳过。每个非空层构建后重新发现，按清单中的实际位置从 1 编号，保留同组所有测试。产品提供组识别、命令、环境和 lint。发现非零退出、清单损坏、缺组、构建或执行失败均终止。

## 跨目录使用编译数据库

原处读取用 `compile_database::read`。合并前对每个输入调用 `read_bound`，再按顺序追加和写出。相对工作目录以数据库入口所在目录为基准，保留 Unix 链接及其后的 `..`。裸工具名仍由调用方查找。通用读取保留同源多配置，源筛选、去重及工具链策略归产品。

## 文件集发布中断

所有写者共用稳定父目录和可信的 `.yuki-xtask-locks`。按父目录加锁后，在 `directory-v1/<目标名>` 中检查登记的名称与新旧目录身份。Unix 核对设备和 inode，Windows 用创建时间辅助判断，要求合作写者独占事务路径。旧树已移走且暂存树仍在时先恢复旧树。新树已就位且暂存树已移走时清理备份。归属不清时保留并报告路径，旧版同名近似备份不自动处理。登记前进程退出可能留下未登记的候选目录。读者仍可能看到切换空档，不承诺断电持久性。

## Git 依赖升级

`test_scope::git_dependency_consumers` 接受完整 Cargo 解析结果、Git URL、更新前后完整提交和非构建路径判定。调用方先确认只有版本替换，包的源码按各自的 src 目录隔离，并确保变更期间依赖声明不变。函数在 Cargo 的现有检出中比较 Git 对象，按包清单目录匹配 Rust 源码，沿解析边穿过外部依赖，遇到工作区成员即停止。调用方再从这些入口计算本地消费者闭包，并叠加产品改动。缺失对象、构建边界、未知文件、空结果等返回 None，调用者须保守扩大范围。测试使用真实 Git 临时仓库，不在 Miri 执行子进程。

## 原生构建与增量静态检查

`native_build::lock_build_tree` 互斥写入同一个可信构建目录。所有入口必须遵循同一协议，持锁期间保持目录和锁文件稳定。调用方在配置、生成和构建期间持有返回值，并在等待其他可能获取该锁的工具前释放。`bounded_jobs` 按调用方上限、可用 CPU 和请求值计算正整数，非法输入回退到 1。并行资源、跨进程隔离与具体测试命令由消费方决定。

可选 `tidy-cache` feature 启用 `tidy_cache::TidyCache`，复用 `download` 的 SHA-256 和锁定的 shlex 2.0.1（MIT 或 Apache-2.0）解析 POSIX 参数。仅适用于本地可信的 Clang 编译记录及无隐式驱动配置的固定 LLVM 安装。预处理器与检查工具须使用相同前端和资源，独立更新的运行时库要计入策略。调用方提供工具路径和包含检查选项、外部配置和环境差异的策略标识，确保扫描只读且使用相同的编译数据库和环境。工具或数据库更新后重新创建缓存实例。Windows、不可重放的选项和异常预处理均回退到实际检查。

每个源路径只保留最近一次稳定成功的摘要。输入覆盖工具内容、策略、编译记录、源路径祖先的 .clang-tidy、保留包含及注释的重写结果和宏展开文本。源文件与生成头需在检查时保持稳定。缓存命中仍需执行预处理。输出异常、动态时钟宏诊断、记录缺失或损坏时重新检查。扫描失败原样返回，检查前后摘要不一致时不更新记录。记录不作为跨机器的可信验证证据。

可在 Unix 设置绝对路径 `YUKI_TEST_CLANGXX`，运行 `cargo test --locked -p yuki-xtask --all-features --lib real_clang_tracks_headers -- --ignored`，额外验证实际 Clang 的注释变更与时钟宏回退。
