# Rust 编码与工具链

适用于本仓库的 Rust crate、CLI 和工程工具。crate 准入与依赖方向见[分层与依赖](layering.md)，注释要求见[注释规范](comments.md)，测试入口见[测试规范](testing.md)。

## 版本与工具链

- 工作区使用 Rust 2024 edition；MSRV 为 Rust 1.100，见根 [Cargo.toml](../../Cargo.toml)。根 [rust-toolchain.toml](../../rust-toolchain.toml) 固定当前工具链 `1.100.1`，并安装 `rustfmt`、`clippy`。修改 edition、MSRV 或工具链时，分别评估语法/API、依赖和三个 CI 平台，不以升级工具链替代 MSRV 验证。
- `rust-toolchain.toml` 中的 `profile = "minimal"` 是 rustup 安装组件的配置，不是 Cargo 编译 profile。当前根清单没有自定义 `[profile.*]`；构建使用 Cargo 默认 profile。若新增 profile，记录其用途并核对开发、测试与发布入口。
- 质量命令使用仓库 `.cargo/config.toml` 中实际登记的 Cargo aliases；完整入口见[CI 与质量入口](ci.md)。不要依赖未登记的 Panta 命令或假定存在 native 工具链。

## 编码规则

- workspace Rust lint 将 `warnings` 设为错误；Clippy 禁止 `unwrap_used` 和 `expect_used`。业务和外部输入路径用 `Result` 表达可恢复失败，在调用边界补足上下文。测试中也优先检查错误，只有明确不可恢复的测试夹具断言才使用显式 panic。
- workspace `unsafe_code = "forbid"`。`yuki-platform` 对平台实现设为 `deny`，少量已审查模块通过模块级 `#[allow(unsafe_code)]` 开放窄边界。除获准边界外不得新增 `unsafe`；新增例外需说明调用理由、限制作用域，并为每个 unsafe 块提供 `// SAFETY:` 依据。不得无依据实现 `Send` / `Sync`。
- 错误类型应保留调用方需要判断的结构；不要为统一返回类型而丢失操作、路径或底层错误信息。路径使用 `Path` / `PathBuf`，不假定系统路径均可无损转换为 UTF-8。
- 类型和模块采用 Rust 常规命名：类型、trait、枚举使用 `PascalCase`；模块、函数和变量使用 `snake_case`。公共 API 采用标准库类型或 kit 自有契约，不暴露消费仓领域模型。
- 可选能力使用默认关闭的 Cargo feature，并按实际平台声明依赖。默认 feature 保持最小；调整 feature 时检查依赖解析图及目标平台行为。
- crate 名称和依赖边遵循[分层与依赖](layering.md)。`yuki-agent-core`、`cae-mesh`、`yuki-platform`、`yuki-xtask` 与 `xtask` 的职责以[架构说明](../architecture/README.md)和各 crate 文档为准。

## 验证入口

- `cargo format --check` 检查 Rust 格式；`cargo lint --check` 检查分层和全工作区、全 feature Clippy。二者是仓库 alias，不等同于裸 Cargo 子命令。
- 日常增量验证先运行 `cargo test-plan`，再用 `cargo verify-changed` 检查受影响包及消费者。完整 Rust 工作区门禁为 `cargo quality`；具体测试覆盖见[测试规范](testing.md)。
- 依赖采用锁文件构建时使用 `--locked`。CI 与质量入口均锁定 Cargo 依赖；不得把只在本机可解析的未锁定依赖状态当作验证通过。
