# 022 · 分层 CI 与共享 Actions

- 状态：done
- 依赖：018、021
- 创建 / 更新：2026-12-14 / 2026-12-14

## 目标与范围

参考 Aoidos-Games/aoidos-kit 3f533369b355716f67163d22db8f3137b558adc5，发布组织共用工具链、依赖和工具缓存。保留现有调用接口和 packages 并集，供 Panta 固定合入 SHA 后调用。

## 实施与验收

验证锁定依赖图、直接包与传递消费者分离、未知或空输入全量回退、CLI 拒绝非法参数、矩阵空集与失败传播、仅受信 main 单实例保存。执行 quality、ub-check、dependency-audit、分领域及独立终审和 PR CI。

## 验证与评审

- 2026-12-14，仓库根目录，macOS arm64，Rust 1.100.1。cargo test-plan --ci --base origin/main 输出四成员全量 L2。cargo dependency-audit 退出 0，有未使用许可等警告。首次 verify-changed 与其他 feature 构建并行时 Qt 查询拿到默认二进制，隔离 CARGO_TARGET_DIR 后通过。
- actionlint、Bash 步骤 ShellCheck、工具版本与目录、Windows 可执行文件及版本标记正反例、20 组保存触发、真实临时项目一方产物清理检查通过。实际跨平台执行及受信缓存写入以 Actions 为准。
- 实施、分领域检查和终审代理模型与推理强度均未知。Rust 接口、分层、CLI、测试只读检查未发现阻断问题。Actions 和工作流检查指出每周测试说明过期，已同步。旧函数及 packages 继续支持。新增字段使旧版外部完整结构体字面量或穷举解构需补字段或使用 ..，Panta 无此用法。
- cargo quality、cargo ub-check 均退出 0。Miri 通过 27 项网格、39 项工具库、27 项平台库和 1 项崩溃处理测试。最终独立评审覆盖全部 17 个文件，无新增问题。PR 检查作为合并前单独门禁。
