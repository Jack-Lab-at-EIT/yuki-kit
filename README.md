# yuki-kit

面向多个产品的 Rust 基础库工作区，采用 Apache-2.0。

| Crate | 职责 |
| --- | --- |
| [`yuki-agent-core`](ai-docs/architecture/yuki-agent-core.md) | 离线对话、工具串行调度与预算 |
| [`yuki-agent-providers`](ai-docs/architecture/agent-providers.md) | OpenAI 与 DeepSeek 协议编解码 |
| [`cae-mesh`](ai-docs/architecture/cae-mesh.md) | 线性四面体质量、外边界、面连通、路径和截面 |
| [`yuki-platform`](ai-docs/architecture/yuki-platform.md) | 宿主、文件、进程及可选系统能力 |
| [`yuki-xtask`](ai-docs/architecture/yuki-xtask.md) | Cargo 元数据、依赖分层、增量验证和开发工具 |
| [`xtask`](ai-docs/architecture/xtask.md) | 本仓库质量检查和 Git hooks 入口 |

```sh
cargo hooks install
cargo test-plan
cargo verify-changed
cargo quality
```

`cargo verify-changed` 检查本地变更涉及的 Rust 包和消费者。`cargo quality` 执行工作区格式、分层、Clippy、测试及 hooks 编译检查。默认工作区验证用锁定的 Rust 工具链和 Cargo 依赖。

[协作指南](AGENTS.md) · [架构](ai-docs/architecture/README.md) · [性能基准](ai-docs/benchmark/README.md) · [任务进度](ai-docs/task-index.md)

## 致谢

yuki-kit 的 Agent 会话管理、上下文压缩和提示缓存设计参考了 [OpenAI Codex](https://github.com/openai/codex)。感谢 Codex 的维护者和贡献者公开实现与测试，让我们能学习这些设计在实际对话中的取舍。
