# 测试目录与验证入口

本文说明 yuki-kit 当前 Rust 测试的归属和验证命令。这里只维护试验设计库、拟合库、材料库、网格库、后处理库、基准二进制与仓库 CLI 测试；产品仓的 C++、CMake、Qt/QML 和窗口测试由消费仓负责。

## 测试归属

- crate 私有单元测试使用源码内 `#[cfg(test)] mod tests`，测试与其模块放在一起。短小、强依赖实现细节的用例可内联；较大的用例可放入同目录的测试模块文件，由父模块显式注册并保持对子模块私有项的访问。
- 跨 crate 的公开 API 测试放所属 crate 的 `tests/` 目录，只依赖公开接口。通用进程夹具优先采用 Rust，系统专属断言按目标平台启用。
- 共享测试辅助代码只有在多个测试真实复用时才抽取；固定回归输入归入所属 crate 的测试目录。测试不应复制实现、依赖执行顺序或通过重复调用虚增覆盖率。
- 每个测试验证可观察行为、不变量和失败语义。涉及文件、进程、平台 feature 或并发时覆盖相应错误和清理路径；平台专属语义须在目标平台运行验证。

## CAE 样例

合成样例写明坐标系、单位约定、拓扑与预期方向。外部样例附来源和分发许可。浮点断言记录相对或绝对误差依据，索引、首个失败单元、面归属和错误种类精确比较。

`cae-bench` 二进制在优化构建下单独测量。常规测试检查返回值、统计和错误路径，避免以墙钟耗时作为通过条件。

## 本地命令

```sh
cargo test-plan                 # 查看工作树变更的受影响包和消费者
cargo verify-changed            # 检查受影响的格式、分层、Clippy 和测试
cargo test --locked --workspace # 运行工作区默认 feature 下的单元、集成和文档测试
cargo test --locked -p xtask --all-features
cargo quality                   # 完整质量入口，包括格式、分层、全 feature Clippy、测试和 hooks 构建
cargo ub-check                  # 固定 nightly 下的 Miri 检查
cargo coverage                  # 生成全 workspace 覆盖率报告
```

`cargo test-plan` 与 `cargo verify-changed` 由 kit 的 `xtask` alias 提供。公共构建输入或无法可靠分类的变更按工具规则扩大范围。`cargo quality` 执行默认 workspace 测试，并额外执行 `xtask` 的全 feature 测试。

## CI 与动态检查

- [CI](ci.md) 在 Linux 上运行 PR 选测。默认测试覆盖单元和文档用例，选中的 `xtask` 还运行全 feature 测试。[每周诊断](../../.github/workflows/weekly.yml)定时运行或按默认选项手动触发时，在 Linux、Windows、macOS 上执行全量质量检查，每个宿主在同一作业内逐包执行。手动启用 `native-assets` 时只验收三平台的 LLVM 和 Qt 制品。
- `cargo ub-check` 使用固定 nightly 对 `cae-doe`、`cae-fit`、`cae-material`、`cae-mesh`、`cae-post` 运行 Miri 库测试。可指定一个或多个库，例如 `cargo ub-check cae-doe cae-fit`。
- `cargo coverage` 在 `target/rust-coverage/` 写入报告，覆盖全 workspace、全 feature，并按 crate 汇总行覆盖率；摘要按包归属统计，排除独立测试文件和非生产 target 入口，保留内联测试。零行单列，缺失或矛盾的计数会使汇总失败。当前 85% 数值是报告对照基线。覆盖率不能替代行为断言。
- 仅 Miri 快速模式使用小夹具。测试须保留并行分组、跨块取消、首错和顺序断言。普通测试及完整 Miri 使用原规模与生产阈值。
- Miri 和覆盖率使用独立构建目录或工具链设置。记录验证结果时注明命令、平台、工具链、退出状态及未覆盖的目标平台行为。
