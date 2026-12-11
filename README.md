# yuki-kit

面向多个产品的 Rust 基础库工作区，采用 Apache-2.0。

| Crate | 职责 |
| --- | --- |
| `yuki-platform` | 宿主、文件、进程及可选系统能力 |
| `yuki-xtask` | Cargo 元数据、依赖分层、增量验证和开发工具 |
| `xtask` | 本仓库质量检查和 Git hooks 入口 |

```sh
cargo hooks install
cargo test-plan
cargo verify-changed
cargo quality
```

`cargo verify-changed` 检查本地变更涉及的 Rust 包和消费者。`cargo quality` 执行工作区格式、分层、Clippy、测试及 hooks 编译检查。默认工作区验证用锁定的 Rust 工具链和 Cargo 依赖。

[协作指南](AGENTS.md) · [架构](ai-docs/architecture/README.md) · [任务进度](ai-docs/task-index.md)
