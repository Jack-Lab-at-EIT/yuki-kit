# 044 · 复用上游通用库

- 状态：done
- 依赖：[043](043-native-verification.md)
- 创建 / 更新：2026-12-18 / 2026-12-18

## 目标与范围

保留 cae-mesh 和仓库 xtask，移除四个通用库的本地副本，CLI 锁定 Apache-2.0 上游 Yuki-Nagori/yuki-kit 的 d75a4471f40876369ce7ed89278356dd8af50a43。同步来源审计、选测、CI、文档和消费者迁移说明。下游维持原锁定版本，本次不修改其他仓库。

## 实施与验收

- 验证网格库无依赖，CLI 默认与全 feature 可用，选测拒绝已移除的包。
- 检查 CI 缓存和审计来源，验证本地质量、Miri 和文档链接。升级失败时消费方恢复原清单和锁文件。

## 验证与评审

2026-12-18 在仓库根目录，macOS aarch64，Rust 1.100.1。

- `cargo test-plan` 选择两个包，`cargo verify-changed`、`cargo quality` 和 `cargo dependency-audit` 通过。精简无匹配许可证后复验四项审计通过。
- `cargo tree --locked --workspace --all-features` 确认网格库零依赖，CLI 的 llvm 和 qt 按需转发。临时消费项目使用本仓库 f033bb0 的原样网格库与上游四个库，按现有消费方 feature 并集执行 `cargo check --offline` 通过，未构建完整产品。
- 历史链接固定至原提交。相对链接、章节锚点和 `git diff HEAD --check` 通过。未运行其他宿主、托管 CI 或手动制品下载。
- 两名 gpt-6-luna（medium）分别适配 CLI 与文档。主代理删除原平台诊断留下的重复 Miri 调用，保留隔离检查。两名 gpt-6.1-terra（medium）只读检查接口、依赖、CI 与文档，未报告阻塞问题。
- `cargo ub-check` 使用 nightly-2026-11-19，38 项网格测试全部通过。CLI 补齐全 feature Clippy 调度断言后，复跑选测、增量和完整质量检查通过。
- gpt-6.2-sol（medium）独立终审完整差异，`actionlint` 检查两份工作流通过，确认三份 Action 与上游一致。无阻塞发现。采纳文档空格与协议 feature 提示建议，后者是前序迁移说明未明确的配置差异，已核对上游清单。
