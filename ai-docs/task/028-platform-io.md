# 028 · 平台文件事务、测试目录与读取边界

- 状态：done
- 依赖：[027](027-validation-consumers.md)
- 创建 / 更新：2026-12-15 / 2026-12-15

## 范围与验收

- #28 将 tools::Staging 下沉至 yuki-platform，保留旧入口，提供测试目录与并发、冲突和提前返回回归。
- #26 在 file_publication 增加同步后显式提交，验证拒绝、写失败、竞争与清理。
- #30 新增 chunked 模块，验证取消、短读、上限探测、真实 EOF 和错误。
- #29 限定 process 超时接口的输出配置，验证文件和丢弃输出及超时，不新增捕获。
- 同步[平台契约](../architecture/yuki-platform.md)。按 Panta 7f089008 的 tests/support/rust/temp_directory.rs、mesh_assets.rs 与 import.rs 场景独立编写回归，不复制产品代码。

## 验证与评审

2026-12-15，仓库根，macOS arm64，Rust 1.100.1。cargo test-plan、cargo verify-changed、cargo quality、cargo metadata --locked --no-deps --format-version 1、cargo tree --locked -p yuki-platform -e features 通过。平台默认无依赖。测试及工具共用 Staging，移除发布、路径和权限测试的独立目录序号。持有者负责防止暂存路径被复用。进程测试两路各写 1 MiB。

cargo ub-check（nightly-2026-11-19）与 cargo dependency-audit 均退出 0。平台默认和全 feature 由质量入口覆盖。未在本机验证 Linux、Windows 或强制触发硬链接回退。Panta 迁移由下游验收。

实施代理分别负责文件发布、读取和进程。两组只读检查分别覆盖发布与目录所有权、读取与进程及分层和文档。独立终审检查全部 12 文件，均无阻塞发现，无需修订。各代理模型与推理强度未知。
