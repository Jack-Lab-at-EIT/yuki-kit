# 007 · 可复用的工具安装事务

- 状态：done
- 依赖：003
- 创建 / 更新：2026-12-11 / 2026-12-11

## 范围与验收

在 `yuki-xtask::tools` 提供显式缓存根、工具名、制品标识和安装函数的目录安装接口。复用 kit 的文件锁和暂存目录。验证命中缓存、标记后发布、并发复查、安装失败后重试和路径组件验证。版本、制品选择、下载和解包策略由调用者决定。

## 验证记录

macOS arm64、Rust 1.100.1，kit 根目录。`cargo test --locked -p yuki-xtask tools::directory_install_tests` 通过 6 项，覆盖命中、并发修复未完成缓存、失败重试、锁竞争、目录和标识校验。复审后隔离 CargoTool 的缓存命名空间，并让缓存快速路径在标记暂时消失时走锁内复查。最终 `cargo quality` 与 Windows/Linux 全 feature Clippy 通过。Windows/Linux 原生运行留待 PR CI。
