# Panta 接入与版本策略

Panta 在根清单的 `workspace.dependencies` 中通过 HTTPS Git 地址和完整 `rev` 引用 [yuki-agent-core](yuki-agent-core.md)、[cae-mesh](cae-mesh.md)、[yuki-platform](yuki-platform.md) 与 [yuki-xtask](yuki-xtask.md)。成员使用 `workspace = true` 并选择所需 feature。四个库锁定到同一已验证提交。常规构建无需相邻的 kit 工作树。

## 消费端验证范围

以下能力的通用算法与回归测试归 kit，Panta 验证产品适配。路径相对 Panta 的 `crates/`。

| kit 接口 | Panta 调用点或现有实现 | 接入时由 Panta 保留或验证 |
| --- | --- | --- |
| [离线 Agent](yuki-agent-core.md) | [Panta 离线演示](https://github.com/Jack-Lab-at-EIT/panta/blob/7f089008ef3ce8b5cf2f03451a112dc4b69fdcec/ai-docs/modules/agent/runtime.md#L5-L9)用假模型只读查询所选点场的最大值。kit 管理离线 turn、事件协议、时间和上下文预算。 | 按工具白名单检查调用，复核冻结工程资源的授权和修订。成功时由宿主向 UI 提供可信来源，停止时由宿主取消并回收实际作业。 |
| [计算配额](yuki-platform.md) | `panta-core/src/project/compute_budget.rs`，由几何导入、网格进程和质量计算共用 | 保留线程预设和进程级预算。将凭证移交给回收器，无法确认进程退出时停用预算。 |
| [进程进度](yuki-platform.md) | `panta-build/src/archive.rs` 的 `run_tool_command` | 保留下载重试、阶段名和每 30 秒的 PID 进度。核对进程树清理与直接终止子进程的差异。 |
| [受检工具安装](yuki-xtask.md) | `panta-build/src/install.rs` 用 `install_directory_checked_at` 安装默认精简工具 | 保留托管根下的 `tools/<工具名>/<版本>-<SHA-256>` 和 `tools/locks/<工具名>.lock`，沿用 120 秒锁等待上限。核对归档摘要、权限和裁剪结果。热命中须同时满足完成标记和 `Tool::locate_installed`，缺失时持锁复查并校验候选树。 |
| [文件集替换](yuki-xtask.md) | `panta-build/src/atomic_directory.rs` 和 `launcher/build.rs` | 保留翻译文件生成和命名规则。确认读者可接受目录切换间隙。 |
| [质量统计](cae-mesh.md) | `panta-mesh/src/tet_quality.rs`、`panta-core/src/project/step_mesh.rs` | 传入已预约线程数，核对分位数、最差单元和首个失败单元。 |
| [边界定向](cae-mesh.md) | `panta-mesh/src/cavity_boundary.rs`、`panta-mesh/src/gmsh.rs` 和 `panta-core/src/project/mesh_assets.rs` | 按原面顺序关联分组，保留单型腔和连通性校验。 |
| [平面截取](cae-mesh.md) | `panta-mesh/src/section.rs` 和 `panta-core/src/project/step_mesh/section.rs` | 管理取消和请求状态，按来源单元恢复区域。复核混合尺度下的共面容差。 |

远程模型接入、写入和作业调度不在当前离线演示范围内。

网格 IR、工程资产、DSL、求解协议及 CXX、Qt、OCCT、Gmsh、VTK 适配归 Panta。`panta-build/src/cargo_artifacts.rs` 依赖 launcher 指纹布局，`panta-file-exchange/src/parser/vtk/framing.rs` 依赖 vtkio 与本地解析器，均留在产品仓。

受检安装回归使用临时缓存和合成安装闭包，覆盖热命中不创建锁、两个消费者并发修复同一目录只发布一次、失败保留原树及重试成功。[Panta 任务 241](https://github.com/Jack-Lab-at-EIT/panta/blob/6b6f725e84f3ff383afb5cbabc3a85ccb05179cb/ai-docs/task/241-kit-consumers.md) 记录了 macOS 验证，未验证 Windows 冷缓存并发安装。

## 升级与回退

以下清单适用于 Panta，其他消费者遵循各自的版本固定策略。按 [Panta 依赖获取规范](https://github.com/Jack-Lab-at-EIT/panta/blob/main/ai-docs/standards/dependency-acquisition.md) 核对 [CI](https://github.com/Jack-Lab-at-EIT/panta/blob/main/.github/workflows/ci.yml)、[Nightly](https://github.com/Jack-Lab-at-EIT/panta/blob/main/.github/workflows/nightly.yml) 和[打包](https://github.com/Jack-Lab-at-EIT/panta/blob/main/.github/workflows/package.yml) 中所有共享 Action 引用，包括 `project-toolchain` 与 `cargo-tool-cache`。

1. 选择 Cargo 可获取且已通过目标平台验证的 kit 提交。在同一变更中更新根 `Cargo.toml` 的 kit `rev`、`Cargo.lock` 和上述三个工作流的全部 kit Action 引用，核对它们指向同一完整提交 SHA，保留各调用方需要的 feature。
2. 替换本地实现时对照上表验证行为，同时清理旧源码、成员注册、构建监听、选测和质量配置。
3. 验证干净构建与增量构建，检查 Rust FFI 静态库与原生链接产物是否刷新。kit 验证共享库，Panta 验证产品调用链。
4. 回退时将根清单、锁文件和 CI、Nightly、打包中的所有 kit Action 引用一起恢复到原版本，再核对各处完整 SHA 一致。若此次接入还移除了本地实现，须同时恢复对应源码和检查入口。

历史接入见[平台库](../task/002-panta-integration.md)与[工程工具库](../task/004-panta-xtask-integration.md)任务。
