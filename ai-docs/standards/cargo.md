# Cargo 工作区

- 根清单显式声明 `resolver = "3"`。现有成员按实际职责维护，共享包属性和 lint 从 workspace 继承。平台依赖按目标与 feature 声明。 [分层与依赖](layering.md)
- 提交 `Cargo.lock`。常规 CI 使用锁定解析。变更依赖后比对实际受影响的包、来源和 feature，避免无关重锁。消费仓锁定 kit 的完整 Git revision，并维护自己的锁文件。 [Panta 接入](../architecture/consumer-integration.md)
- 构建脚本的主机和目标分开处理。生成产物写入 `OUT_DIR`，显式登记会影响重建的输入文件和环境变量。
- 通过 kit 根目录的 Cargo 别名使用工作区入口，改变别名或工作区成员时同步选测、测试和维护文档。 [CI 与质量入口](ci.md)
