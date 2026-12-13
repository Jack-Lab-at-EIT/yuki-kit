# 依赖来源、锁定与审计

本仓库是 Apache-2.0 Rust 基础库工作区。依赖需保持可复现、来源可核对，并遵守产品无关的 crate 边界。包的依赖方向见[分层与依赖](layering.md)，Rust 工具链见[Rust 规范](rust.md)。

## Cargo 依赖

- workspace 提交 `Cargo.lock`。构建、测试、质量检查与依赖审计使用锁定依赖；依赖变更应同步 crate manifest、锁文件和任务记录。检查实际启用 feature 与目标依赖，不以 manifest 声明代替解析结果。
- 当前锁文件依赖来自配置的 registry；没有登记 Git 源依赖。新增 registry 或 Git 依赖前确认来源、用途、feature、目标平台、许可证和维护状态。Git 依赖必须在锁文件中固定可核验的 revision，不能依赖可移动分支或 tag 来保证复现。
- `deny.toml` 将未知 registry 与未知 Git 来源设为拒绝，禁止通配符版本，并限制 Windows `windows-sys` / `windows-link` 的重复版本。新增来源或审计例外须同步更新策略、解释理由并复核 lockfile。
- 默认 feature 保持最小。新增可选依赖时放入对应 feature，并确认不启用该 feature 的依赖图仍符合[分层规则](layering.md)。平台专属依赖应使用目标条件声明，并在目标平台验证。
- 版本升级应检查变更记录、RustSec 公告、许可证、MSRV、三个目标平台和间接依赖影响。不要只为消除重复版本而进行无依据的大范围升级。

## 来源、许可证与安全检查

- 根 `LICENSE` 规定本仓库代码采用 Apache-2.0；该许可不自动覆盖第三方依赖。`deny.toml` 是依赖许可白名单的权威配置，新增许可证前核实对应 crate 的实际许可和兼容条件。
- `cargo dependency-audit` 使用锁定的 cargo-deny 对全部 feature 检查 RustSec 公告、依赖策略、许可证和来源。PR/main CI 执行审计；nightly 也会执行。发现公告时评估可用修复、受影响 feature 与目标，并记录无法立即升级的原因及重评条件。
- 每周 Dependabot 检查 Cargo 依赖与 GitHub Actions。更新 PR 仍需按锁文件、feature 图、目标平台测试和审计结果评估。
- 依赖和工具缓存只用于加速，不是来源证明。缓存命中也必须服从 Cargo 锁文件及审计策略；清理 `target/` 或工具缓存不得改变依赖解析结果。

## 外部工具与 native 制品

- kit 当前由 rustup 按根 [rust-toolchain.toml](../../rust-toolchain.toml) 获取 Rust 1.100.1 和声明的组件。质量命令需要的 cargo-deny、cargo-llvm-cov 等工具由 `yuki-xtask` 按固定版本安装并缓存在工作区工具目录；安装实现、摘要和失败行为以实际代码为准。
- `yuki-xtask` 的 `download` feature 提供通用下载与 SHA-256 校验。目录安装事务可独立使用；默认 feature 不下载或选择任何制品。消费方负责选择制品、来源、摘要、解包方式和许可。
- [可选 LLVM 与 Qt 制品](../task/009-optional-native-tool-assets.md)通过独立 feature 启用。制品从上游下载并校验固定 SHA-256，默认构建与验证无需联网获取。具体入口见[工程工具](../architecture/yuki-xtask.md)。

## 当前平台范围

Cargo-deny 的解析目标为 `aarch64-apple-darwin`、`x86_64-pc-windows-msvc` 和 `x86_64-unknown-linux-gnu`，与当前 CI 的 macOS、Windows、Linux 测试矩阵相对应。审计目标列表不是额外的平台支持承诺；目标行为以对应平台的实际测试证据为准。
