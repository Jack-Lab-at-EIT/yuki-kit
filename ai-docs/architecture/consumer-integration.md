# Panta 接入与版本策略

1. 先完成 [001 · kit 工作区与平台库迁入](../task/001-workspace-and-platform.md)。在 kit 的默认分支形成可供 Cargo 获取、经三平台验证的提交。交接前核对迁入基线与 Panta 副本之间的差异，期间发生的修复一并纳入接入版本。
2. 在 [002 · Panta 接入 kit](../task/002-panta-integration.md) 中，将 Panta 根清单的 `workspace.dependencies.yuki-platform` 切换到 kit 的 HTTPS Git 地址，并用完整 `rev` 锁定提交。保留各消费者的 `workspace = true` 与 feature 配置，更新并提交 Panta 自己的 `Cargo.lock`。
3. 同一 Panta 变更移除原 workspace 成员和源码，并调整构建监听、变更选测、分层、Windows 测试、Miri 和覆盖率入口。kit 承担平台库自己的验证，Panta 承担产品行为和 native 集成验证。

kit 是接入后的权威源码。基线升级走独立的 Panta 变更，同时更新 `rev` 和 lockfile。常规构建只需检出 Panta 并能获取 Cargo 依赖，CI 也应在没有相邻 kit 检出的环境中验证。初期沿用 `publish = false`，Git 可直接消费该包。[工程工具库](xtask.md) 接入后，Panta 的两个 kit 依赖一起更新到同一已验证提交。发布到 registry 留待有明确的外部分发需求时决定。

迁移验证应覆盖从锁定依赖的干净构建，以及在已有构建目录中更新锁定提交的增量构建，重点核对 Rust FFI staticlib 和 native 链接产物刷新。接入变更回退时应同时恢复 Panta 原清单、锁文件、源码与检查入口。接入完成后的常规依赖回退将 `rev` 与 lockfile 一起恢复到已验证版本。
