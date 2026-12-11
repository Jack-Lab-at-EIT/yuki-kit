# 架构总览

`yuki-kit` 承接能独立构建、测试和演进的 Rust 基础库。Panta 是首个计划消费者。工作区提供平台原语、共享工程工具和仓库自己的检查入口。验证及接入进度见[任务索引](../task-index.md)。

```mermaid
flowchart LR
    P["Panta · 构建、应用、文件交换、桥接、启动和验证"] --> Y["yuki-platform"]
    Y --> S["Rust 标准库与按目标启用的系统绑定"]
    T["panta-tests · 质量入口"] --> X["yuki-xtask"]
    T --> B["panta-build · Panta 原生构建支持"]
```

| 专题 | 决策 |
| --- | --- |
| [平台原语](platform.md) | 首批整体迁入现有 `yuki-platform`，随 crate 迁移测试并保持调用契约 |
| [工程工具库](xtask.md) | 在 kit 建立 `yuki-xtask`，由 `panta-tests` 复用 Cargo 元数据与依赖图 |
| [Panta 接入](consumer-integration.md) | kit 先确立可消费的基线，Panta 再按固定 Git 提交接入并移除仓内副本 |
| [分层与依赖](../standards/layering.md) | 新成员按消费者、维护周期和编译边界准入 |

## 后续候选

空间基础库需要先有共享的坐标、单位和精度契约，以及实际消费者。Panta 的网格 IR、工程资产、DSL、求解协议及其 CXX、Qt、OCCT、Gmsh、VTK 适配归 Panta。

## 设计来源

- Aoidos 提供组织级 Cargo 工作区、平台基础与工程调度分层的参考。其消费者接入任务把固定 Git 引用和内部 registry 列为备选，本设计选择固定 Git 提交。 [Aoidos 架构](https://github.com/Aoidos-Games/aoidos-kit/blob/edb53237fc60f67ba0da9379fedc6a7263407fe6/ai-docs/architecture/layering.md) · [Aoidos 接入任务](https://github.com/Aoidos-Games/aoidos-kit/blob/edb53237fc60f67ba0da9379fedc6a7263407fe6/ai-docs/task/003-consumer-integration.md)
- Panta 已把平台原语从产品逻辑分出，支持独立测试，并约定 `yuki-*` 的单向依赖。 [Panta 任务 187](https://github.com/Jack-Lab-at-EIT/panta/blob/39b7c40e396db4f4a635a0870ca8685f4d44e3b1/ai-docs/task/187-platform-crate-boundaries.md)
