# 提交与分支规范

## 变更一致性

在专用工作分支开发，通过 PR squash 合并。每个提交完成一个可验证的变更单元，核对调用点、锁文件、配置、测试、文档和所属任务。提交前检查暂存差异，保留其他人的工作和暂存状态。提交、推送、PR 合并及共享历史改写遵循当前会话授权。GitHub 操作使用已认证的 `gh`。

提交标题使用 `type(scope): 具体行为`。正文登记 `Task`、`Validation`、`Cleanup`、`Compat`。验证写实际入口和结果，清理与兼容按[代码生命周期](code-lifecycle.md)记录。新兼容例外须可定位并有删除条件。

## Hooks 与合并

使用 `cargo hooks install` 编译并安装 Rust hooks。`pre-commit` 拦截在本地 `main` 提交，`pre-push` 运行 `cargo format --check`。安装目录位于 Git 公共目录的 `yuki-kit-hooks/`。旧 `.githooks` 只有在两个 hook 与当前生成的二进制一致且目录只含已知文件时才迁移。相对路径逐 worktree 核对，无法核实归属时保留现有配置并报错。

`main-lock` 禁止删除与非快进更新，要求通过 PR 合并。合并后快进本地 `main` 并核对与远端一致。仅在能确认分支头已被合入时清理本地工作分支。若发生 squash，核对合并提交和实际 PR 头以验证已纳入的内容。发现本地改动或分叉时保留现场并记录原因。
