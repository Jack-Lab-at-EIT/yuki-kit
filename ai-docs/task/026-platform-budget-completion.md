# 026 · 无竞争预算申请与执行器完成回执

- 状态：done
- 依赖：[012](012-executor-idle-reuse.md)、[024](024-budget-snapshot-install.md)
- 创建 / 更新：2026-12-14 / 2026-12-14

## 目标与范围

本次只改 [yuki-platform](https://github.com/Jack-Lab-at-EIT/yuki-kit/blob/f033bb0848ab08259d03510cb356a28f9a445efa/ai-docs/architecture/yuki-platform.md) 的 budget.rs、execution.rs 和相应测试。

## 实施与验收

- [#21](https://github.com/Jack-Lab-at-EIT/yuki-kit/issues/21) 无取消源时仅在未停用、空队列且额度充足时直接授予，保留 FIFO、弹性申请和取消顺序。对比预热后等待项创建次数与耗时。
- [#22](https://github.com/Jack-Lab-at-EIT/yuki-kit/issues/22) 保留旧入口。新增 submit_with_completion，工作返回或 unwind 清理后先归还容量，再由同一 worker 在锁外交付一次成功值或 panic 通知。准入失败不交付。其他提交仍可抢占容量，关闭后拒绝新任务并等待回执退出，worker 不得自等。容量为 1，以屏障覆盖关闭、重入、背压、成功与 panic。

## 验证与评审

### 无竞争申请测量

macOS 27.2.1 arm64，Rust 1.100.1。基线 97a1b6a 与候选分别以 `rustc --edition=2024 -O` 编译 budget.rs 和同一临时驱动。单线程创建容量 4 的预算，每次 `reserve_blocking(1, 4)`，对凭证的 amount 调用 black_box 后销毁凭证。每进程预热 1 万次，再用 Instant 测 100 万次，交替启动 11 轮。等待项单独用两版相同的线程本地计数器配合 `-O --test` 统计，预热后清零，计时版不插桩。

| 100 万次申请 | 基线 | 候选 |
| --- | --- | --- |
| 等待项创建次数 | 1,000,000 | 0 |
| 总耗时中位数 | 24.47 ms | 8.24 ms |

仅代表无竞争预算原语，不推断产品窗口响应。保留有取消源的回调顺序和锁外调用，未新增依赖或产品逻辑。

### 验收结果

- 2026-12-14，macOS arm64。预算 11 项、执行器 17 项均通过，在同一份默认 feature 测试二进制上连续运行这 28 项 20 轮全部通过。新增的 6 项在 Miri 下也全部通过。容量 1 的测试以通道和条件变量控制工作、回执与外部关闭顺序，旧失败回调继续占用容量。
- `cargo test-plan` 选中 yuki-platform、yuki-xtask、xtask。`cargo verify-changed`、`cargo quality`、`cargo ub-check` 均通过，含默认及全 feature 测试与新接口文档示例。`cargo dependency-audit` 在允许锁定公告缓存后通过，6 条许可白名单未命中警告。未在 Linux 或 Windows 实跑。
- 预算实施子代理、预算与执行器分领域只读检查及独立终审的模型和推理强度均未知。分领域核对公平性、取消、性能证据、容量归还、回执重入、panic、清理和关闭，未发现实质问题。终审覆盖全部 5 个文件，无新增发现。未改动下游仓库或旧接口契约。
