# 011 · 依赖版本与性能复核

- 状态：done
- 依赖：005、006、007、008
- 创建 / 更新：2026-12-11 / 2026-12-11

## 范围

复核工作区当前锁定版本、目标和 feature 依赖图，比较 Rust 标准库和上游官方供给。以本机可重复的 release 样本评估新增接口的主要路径，不以微基准外推端到端工作负载。LLVM 和 Qt 实际制品供给由 [009](009-optional-native-tool-assets.md)验收。

## 版本与选型

| 依赖 | 当前解析 | 决定 |
| --- | --- | --- |
| `serde`、`serde_json` | 1.0.228、1.0.157 | 编译数据库使用类型化 serde。锁文件已经包含这些版本，本次启用现有 `serde_derive 1.0.228`，没有升级包版本。保留现有 `serde_json` 精确约束。 |
| `sha2` | 0.11.3 | 保持在 `download` feature 下，默认工具路径不承担摘要依赖。 |
| `rustix`、`libc` | 1.1.6、0.2.191 | 继续用于目标平台上的无覆盖文件发布与崩溃处理。标准库 `rename` 可能替换现存文件，语义不满足无覆盖发布。 |
| `windows-sys`、`windows-link` | 0.61.2、0.2.1 | 保留同一套 Windows 绑定；协调升级前维持 [005](005-windows-dependency-alignment.md) 的消费者约束。`windows-sys` 本身来自 Microsoft 的 Windows Rust 绑定。 |
| `cc` | 1.13.0 | 由 Windows 的 `sdk-discovery` 显式启用。保留 MSVC 探测适配，Rust 标准库没有等价的 SDK 探测接口。 |

目录安装使用 Rust 1.89 起提供的 `File::try_lock`，与 kit 的 MSRV 1.100 兼容。Panta 现有 `fs4` 的兼容迁移应在真实消费者中复核锁文件身份和竞争行为。有界执行器继续使用标准库；容量包含运行中与排队作业。标准库 `sync_channel` 只提供单接收方，无法直接替代完整契约。 [File](https://doc.rust-lang.org/std/fs/struct.File.html#method.try_lock) · [rename](https://doc.rust-lang.org/std/fs/fn.rename.html) · [sync_channel](https://doc.rust-lang.org/std/sync/mpsc/fn.sync_channel.html) · [Windows Rust 绑定](https://github.com/microsoft/windows-rs)

编译数据库的文件格式采用 Clang 官方规范。`arguments` 优先，保留原始表示。相对工作目录以数据库所在目录为基准，解析不消去可能跨符号链接的路径段。LLVM 优先评估官方 release 制品。Qt 官方 CLI 可选择组件；上游供给、平台 ABI、组件与许可由对应制品配置验证。 [Clang 数据库规范](https://clang.llvm.org/docs/JSONCompilationDatabase.html) · [LLVM 发布](https://releases.llvm.org/) · [Qt 官方安装 CLI](https://doc.qt.io/qt-6/get-and-install-qt-cli.html)

## 性能验证

本机 macOS arm64，Rust 1.100.1，release。独立临时 Rust 调用方使用公开 API。预热 3 次，测量 9 次取中位数；每条记录含目录、源文件、参数数组与输出路径。文件在操作系统缓存内。比较是同一类型的完整反序列化，`BufReader` 将文件交给 serde_json 的 `from_reader`。

| JSON 大小与条数 | 整体读取后 `from_slice` | `BufReader + from_reader` |
| --- | ---: | ---: |
| 320,002 字节／1,000 条 | 1.01 ms | 1.45 ms |
| 3,200,002 字节／10,000 条 | 4.23 ms | 7.49 ms |
| 32,000,002 字节／100,000 条 | 40.92 ms | 79.80 ms |

保留批量读入与 `from_slice`。较大的数据库可按实际内存压力另测；serde_json 也记录了速度与输入缓冲的取舍。目录安装的缓存命中在相同环境下 1,000 次约 13.5 ms。这里只测命中查找，实际下载与解包另测。10,000 个空作业单 worker 约 1.22 ms，四 worker 约 1.17 ms；这组数据仅反映调度开销，不能用于决定实际工程任务的并发度。 [serde_json from_reader](https://docs.rs/serde_json/1.0.157/serde_json/fn.from_reader.html)

## 审计记录

在 kit 根目录使用 CI 同版本的 cargo-deny 0.22.3 执行 `--locked --offline --all-features check`，通告、依赖、许可证和来源检查全通过。`cargo tree --locked --workspace --target all --all-features -d` 未列出重复包。基于已有索引执行 `cargo update --offline --dry-run`，在当前清单约束下无需改版本。没有改写 Windows 版本策略或加入新的运行时库。
