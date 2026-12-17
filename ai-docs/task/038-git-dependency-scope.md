# 038 · Git 依赖版本变更选测

- 状态：done
- 依赖：[017](017-mesh-consumers.md)
- 创建 / 更新：2026-12-16 / 2026-12-16

## 目标与范围

将消费仓实测过的 Git 提交差异及 Cargo 工作区入口识别移交 [yuki-xtask](https://github.com/Jack-Lab-at-EIT/yuki-kit/blob/f033bb0848ab08259d03510cb356a28f9a445efa/ai-docs/architecture/yuki-xtask.md)。调用方负责版本替换验证、可忽略文档清单和下游测试编排。

## 实施与验收

复用已检出的 Git 对象，不拉取历史。直接或经外部依赖到达工作区时返回第一层消费者。缺少对象、变更无法归属、公共输入变化时不缩小范围。验证混合改动、异常输入和工作区边界。

## 验证与评审

- 消费仓先运行真实升级回放、52 项选测测试和 Clippy，覆盖缺失历史、共享构建文件、额外依赖和局部撤回。
- cargo test-plan 选中 yuki-xtask 和 xtask。改用现有 Staging::create 后 cargo verify-changed 通过。分域只读评审覆盖依赖、Git 环境隔离、平台路径和异常回退，模型与强度未知。显式固定夹具对象格式，忽略替代引用并清除外部工作区环境；GIT_DEFAULT_HASH=sha256 下定向测试通过。
- 修复后复验 cargo verify-changed 通过，独立终审核对完整差异无阻塞，模型及强度未知。
