# Panta 接入与版本策略

Panta 在根清单的 `workspace.dependencies` 中通过 HTTPS Git 地址和完整 `rev` 引用 [cae-mesh](cae-mesh.md)、[yuki-platform](yuki-platform.md) 与 [yuki-xtask](yuki-xtask.md)。成员使用 `workspace = true` 并选择所需 feature。三个库锁定到同一已验证提交。常规构建无需相邻的 kit 工作树。

## 消费端验证范围

以下能力的通用算法与回归测试归 kit，Panta 验证产品适配。路径相对 Panta 的 `crates/`。

| kit 接口 | Panta 调用点或现有实现 | 接入时由 Panta 保留或验证 |
| --- | --- | --- |
| [计算配额](yuki-platform.md) | `panta-core/src/project/compute_budget.rs`，由几何导入、网格进程和质量计算共用 | 保留线程预设和进程级预算。将凭证移交给回收器，无法确认进程退出时停用预算。 |
| [进程进度](yuki-platform.md) | `panta-build/src/archive.rs` 的 `run_tool_command` | 保留下载重试、阶段名和每 30 秒的 PID 进度。核对进程树清理与直接终止子进程的差异。 |
| [文件集替换](yuki-xtask.md) | `panta-build/src/atomic_directory.rs` 和 `launcher/build.rs` | 保留翻译文件生成和命名规则。确认读者可接受目录切换间隙。 |
| [质量统计](cae-mesh.md) | `panta-mesh/src/tet_quality.rs`、`panta-core/src/project/step_mesh.rs` | 传入已预约线程数，核对分位数、最差单元和首个失败单元。 |
| [边界定向](cae-mesh.md) | `panta-mesh/src/cavity_boundary.rs`、`panta-mesh/src/gmsh.rs` 和 `panta-core/src/project/mesh_assets.rs` | 按原面顺序关联分组，保留单型腔和连通性校验。 |
| [平面截取](cae-mesh.md) | `panta-mesh/src/section.rs` 和 `panta-core/src/project/step_mesh/section.rs` | 管理取消和请求状态，按来源单元恢复区域。复核混合尺度下的共面容差。 |

网格 IR、工程资产、DSL、求解协议及 CXX、Qt、OCCT、Gmsh、VTK 适配归 Panta。`panta-build/src/cargo_artifacts.rs` 依赖 launcher 指纹布局，`panta-file-exchange/src/parser/vtk/framing.rs` 依赖 vtkio 与本地解析器，均留在产品仓。

## 升级与回退

1. 选择 Cargo 可获取且已通过目标平台验证的 kit 提交。在 Panta 一起更新 `rev` 和 `Cargo.lock`，保留各调用方需要的 feature。
2. 替换本地实现时对照上表验证行为，同时清理旧源码、成员注册、构建监听、选测和质量配置。
3. 验证干净构建与增量构建，检查 Rust FFI 静态库与原生链接产物是否刷新。kit 验证共享库，Panta 验证产品调用链。
4. 常规回退同时恢复清单和锁文件。若此次接入还移除了本地实现，须同时恢复对应源码和检查入口。

历史接入见[平台库](../task/002-panta-integration.md)与[工程工具库](../task/004-panta-xtask-integration.md)任务。
