# 任务索引

当前在 kit 实施工作区、平台库和工程工具。Panta 接入排在 kit 验证之后。

| 编号 | 任务 | 状态 | 依赖 |
| --- | --- | --- | --- |
| 001 | [建立工作区并迁入平台库](task/001-workspace-and-platform.md) | in-progress | 无 |
| 002 | [Panta 切换至 kit 的平台库](task/002-panta-integration.md) | planned | 001 |
| 003 | [建立 yuki-xtask 工程工具库](task/003-yuki-xtask.md) | in-progress | 001 |
| 004 | [Panta 接入 yuki-xtask](task/004-panta-xtask-integration.md) | planned | 002、003 |
| 005 | [统一 Windows 依赖版本](task/005-windows-dependency-alignment.md) | in-progress | 001 |

## 状态

- `draft` · 方案尚在起草。
- `planned` · 已登记实施范围，等待启动或前置任务。
- `in-progress` · 正在实施或验收。
- `blocked` · 任务文件记录具体阻塞和解除条件。
- `done` · 必需验收有实际记录。

新任务使用[模板](task/_template.md)，选取下一个未使用的三位编号。每个任务一个文件，状态与本索引同步。
