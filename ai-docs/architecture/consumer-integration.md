# 共享库接入与版本策略

在消费工作区的 `workspace.dependencies` 中通过 HTTPS Git 地址和完整 `rev` 引用所需的 [yuki-agent-core](yuki-agent-core.md)、[cae-mesh](cae-mesh.md)、[yuki-platform](yuki-platform.md)、[yuki-agent-providers](agent-providers.md) 和 [yuki-xtask](yuki-xtask.md)。成员使用 `workspace = true` 并选择所需 feature。常规构建无需相邻的工作树。

共享库维护通用算法、接口契约与回归测试。宿主管理领域数据、调用授权、取消与资源回收，验证实际调用链和平台行为。工程工具的制品布局、裁剪规则和构建集成由调用方决定。

## 升级验证

1. 更新完整 revision 和锁文件，核对解析来源、版本及 feature。
2. 按[跨仓复用](../standards/ci.md#跨仓复用)核对共享工作流引用与验证入口。若同时使用多个库和共享 Action，将引用固定到同一完整提交。
3. 验证干净构建、增量构建和受影响调用链。涉及并发安装时检查热命中、并发修复、失败保留原目录及重试。
4. 回退时同步恢复清单、锁文件、使用的共享 Action 及对应调用代码，再核对解析结果和测试入口。
