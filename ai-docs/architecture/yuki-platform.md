# 平台原语 · yuki-platform

[`yuki-platform`](../../crates/yuki-platform/src/lib.rs) 封装宿主差异，公开接口使用标准库和本库类型。系统绑定、平台条件和安全前提留在实现内部。

| 能力 | kit 的契约 | 调用方负责 |
| --- | --- | --- |
| 宿主与进程 | 当前编译目标的 OS、架构、是否使用 MSVC ABI 及可执行文件命名，后台启动、进程替换或等待、超时清理、退出码转换 | 程序选择、启动参数、停止与回收、任务状态 |
| 路径与文件 | 保留两种 Windows 设备名判断的输入语义，规范化现存目标并相对已规范化的根检查，提供可用的文件身份、权限和 macOS 文件复制 | 工程与 VTK 索引路径语法、错误映射、资源布局 |
| `credentials` | 按服务和账户读取、更新和清除 Windows 凭据管理器、macOS 钥匙串或 Linux Secret Service。无文件回退 | 选择标识、后台调度、授权和保护明文。Linux 需要用户 D-Bus 会话，账户标识禁用点号，Windows 目标为 `账户.服务`，每次读取显式绑定系统后端 |
| `file-publication` | 同目录候选写入、同步与提交，支持替换或禁止覆盖 | 保持目录稳定、控制提交租约和产品回退 |
| `crash-reporting` | 安装平台崩溃处理并输出记录，保持 Unix 信号和 Windows 异常后的退出语义 | 日志目录、应用标识与调用时机 |
| `sdk-discovery` | 探测 macOS SDK 路径与 Windows MSVC 环境 | Qt 与重库的版本、下载、选择和部署 |
| 有界后台执行 | `execution::Executor` 按调用方设定的 worker 数和在途容量接收作业，支持 panic 回执和关闭后排空 | 工程读写通道、取消、状态提交与终态回执 |

## 并发与进程

`budget::ComputeBudget` 以 FIFO 顺序预约最小至最大额度，有取消源的调用用 `reserve` 在锁外定期检查取消，无取消源的调用用 `reserve_blocking` 等待通知。无取消源且队列为空时，在同一把锁下检查停用状态和可用额度，满足最低请求便直接授予，无需创建等待项。已有队首时小请求也必须排队。每个等待者有独立条件变量，归还或队首离队后仅通知额度足够的队首。将 `ComputePermit` 移交给实际负责回收的线程，销毁凭证后才归还额度。无法确认子进程退出时调用方可永久停用预算并唤醒等待者。

`process::run_with_progress` 按指定正间隔报告 PID 与耗时，回调同步执行并计入时限。两个超时入口保留继承、文件重定向或丢弃输出，禁止传入 `Stdio::piped()`，不会检查或排空管道。超时沿用进程树清理，终止失败时复查进程是否已经自行退出。

有界执行器按需启动 worker，短暂空闲时保留线程以复用，空闲超时后回收。显式关闭停止新的准入，唤醒等待中的 worker 并排空已接受作业。

`submit` 和 `submit_reported` 在工作及失败回调结束后归还容量。闭包内自行发送消息时，收件方可能仍然遇到背压。需要收到结果后立即续交的调用方可使用 `submit_with_completion`。工作正常返回或 panic 清理完成后，执行器先归还容量，再由原 worker 在锁外交付一次 `Result<T, JobPanicked>`。业务失败由 T 表达。回执可以重入提交，没有预留的空位，竞争时仍可能返回 `WouldBlock`。准入失败不产生回执。

回执占用 worker，避免在回执内同步等待同一 worker 的后续工作。外部 `close_and_wait` 拒绝新提交并等待已接受工作和回执退出。从该执行器的工作或回执中调用会返回 `WouldBlock`，不触发关闭。unwind 模式隔离回执 panic，不重试交付。

Windows 依赖 `taskkill /T`，父进程提前退出可能使系统无法定位后代。需要强隔离的调用方应另行管理子进程生命周期。

## 平台与文件边界

平台常量反映当前编译单元。交叉编译时，构建依赖中的常量对应构建宿主，运行时依赖中的常量对应产品目标。

默认 feature 为空，默认实现只用 Rust 标准库。非默认依赖按 feature 和目标声明。工具链要求见 [Rust 规范](../standards/rust.md)。

目录包含检查针对检查时解析得到的现存路径。调用方若需要抵御检查后替换，应按自己的打开与使用方式保证路径身份。发布操作的原子性取决于同文件系统与可用系统原语，调用方继续负责数据持久化。

原生边界沿用 `unsafe_code = "deny"`。现有窄作用域例外限于崩溃处理模块和文件发布模块中的 Win32 调用，复核每处 `SAFETY` 前提及相应平台测试。

验证默认和可选能力分别运行 `cargo test --locked -p yuki-platform` 与 `cargo test --locked -p yuki-platform --all-features`。进程和文件行为以目标系统实测为准。

## 流式读取与发布

`chunked::visit` 读取已打开的输入。限额和可选的精确长度分别传入，预分配提示由调用方保留。达到边界后可允许多读一个字节确认 EOF，该字节不交给访问器。禁止探测时返回 `EofUnconfirmed`。取消、读取失败或长度不符后，调用方丢弃部分摘要或内容。

`visit` 只在读取、重试和探测前检查取消，读中取消仍可能交付当前块，最终 EOF 仍可能返回成功。`chunked::visit_checked` 还在交付有效块前以及普通或探测 EOF 成功返回前检查取消。读后检查保留读取错误、非法计数、输入过短和超限的优先级。两者均无法打断阻塞调用或回滚访问器副作用，发布前仍须按宿主要求复核取消。

`file_publication::StagedFile::prepare` 完成写入、刷新和文件同步。调用方持有租约复核后，在租约释放前调用 `commit`，选择 `Replace` 或 `NoReplace`。拒绝时丢弃候选。析构尽力清理，不保证断电后目录项持久化。直接调用 `publish_without_replace` 时仍由调用方负责同步和残留源文件清理。

## 测试目录

`staging::Staging` 与工程工具的 `tools::Staging` 共用独占创建和析构清理。传入可信且稳定的父目录，使用期间不要复用候选路径。使用工作区依赖的下游成员可移除引用公共测试文件的 `#[path]`，在成员清单添加以下测试依赖。

```toml
[dev-dependencies]
yuki-platform = { workspace = true, features = ["test-support"] }
```

测试函数返回 `std::io::Result<()>` 时，用 `let fixture = yuki_platform::staging::Staging::temporary()?;` 创建夹具，通过 `fixture.path()` 访问目录。需要指定根目录时用 `Staging::create(parent, "case")`。产品数据和断言仍留在测试仓库。

## 凭据依赖

Windows 只按目标名访问，停用 windows-native-keyring-store 的默认 search，保留原生读写、缓冲清理和目标名。Linux 采用 crypto-rust 与 vendored libdbus，运行仍需可访问的 Secret Service。两种链接方式的依赖、产物及临时账号对照见[测量记录](../task/035-credential-costs.md)。

系统链接在 Ubuntu 24.04 的独立 Release 样例中减少 212432 字节，冷构建中位数缩短约 6 秒，但增加 libdbus-1.so.3 运行要求。当前可搬迁应用没有统一安装该库的机制。保留 vendored，只有能管理构建和安装依赖的分发渠道才考虑显式切换。Windows 关闭搜索后仍使用同一版本后端和 account.service 目标，无需凭据迁移。
