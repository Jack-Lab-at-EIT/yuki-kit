# 测试目录与验证入口

本文说明 yuki-kit 当前 Rust 测试的归属和验证命令。这里只维护 Rust 工作区与平台原语测试；产品仓的 C++、CMake、Qt/QML 和窗口测试由消费仓负责。

## 测试归属

- crate 私有单元测试使用源码内 `#[cfg(test)] mod tests`，测试与其模块放在一起。短小、强依赖实现细节的用例可内联；较大的用例可放入同目录的测试模块文件，由父模块显式注册并保持对子模块私有项的访问。
- 跨 crate 的公开 API 测试放所属 crate 的 `tests/` 目录，只依赖公开接口。当前已有的独立集成测试是 `crates/yuki-platform/tests/crash_handler.rs`，用于验证需要子进程隔离的平台崩溃行为。
- 共享测试辅助代码只有在多个测试真实复用时才抽取；固定回归输入归入所属 crate 的测试目录。测试不应复制实现、依赖执行顺序或通过重复调用虚增覆盖率。
- 每个测试验证可观察行为、不变量和失败语义。涉及文件、进程、平台 feature 或并发时覆盖相应错误和清理路径；平台专属语义须在目标平台运行验证。

## 本地命令

```sh
cargo test-plan                 # 查看工作树变更的受影响包和消费者
cargo verify-changed            # 检查受影响的格式、分层、Clippy 和测试
cargo test --locked --workspace # 运行工作区默认 feature 下的单元、集成和文档测试
cargo test --locked -p yuki-platform --all-features
cargo test --locked -p yuki-xtask --all-features
cargo quality                   # 完整质量入口，包括格式、分层、全 feature Clippy、测试和 hooks 构建
cargo ub-check                  # 固定 nightly 下的 Miri 检查
cargo coverage                  # 生成全 workspace 覆盖率报告
```

`cargo test-plan` 与 `cargo verify-changed` 由 kit 的 `xtask` alias 提供。公共构建输入或无法可靠分类的变更按工具规则扩大范围。`cargo quality` 执行默认 workspace 测试，并额外执行 `yuki-platform` 与 `yuki-xtask` 的全 feature 测试。

## CI 与动态检查

- PR 和 `main` CI 在 Ubuntu 24.04、Windows 2025、macOS 26 上运行 workspace 测试，并分别运行 `yuki-platform`、`yuki-xtask` 全 feature 测试。全量 `cargo quality` 在 nightly 三平台执行。
- `cargo ub-check` 使用 `yuki-xtask` 配置的固定 nightly。当前 Miri 范围包括 `yuki-xtask` 库测试，以及启用 `crash-reporting` 的 `yuki-platform` 库测试和 crash handler 集成测试；它不是整个 workspace 的任意 FFI 或操作系统语义证明。
- `cargo coverage` 在 `target/rust-coverage/` 写入报告，覆盖全 workspace、全 feature，并按 crate 汇总行覆盖率；当前 85% 数值是报告对照基线。覆盖率不能替代行为断言。
- Miri 和覆盖率使用独立构建目录或工具链设置。记录验证结果时注明命令、平台、工具链、退出状态及未覆盖的目标平台行为。
