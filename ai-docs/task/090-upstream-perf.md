# 090 · 上游计时、平台工具与按需 Miri

- 状态：done
- 依赖：089
- 创建 / 更新：2026-12-28 / 2026-12-28

## 目标与范围

统一固定上游 062d71e5af5fd088141829ed5a54e9a0571c85ff。使用 yuki-perf，删除本地通用计时库与已上移的通用示例。五库合成场景保留为独立的 cae-bench 可执行包，隔离基准依赖，五个算法库不增加依赖。同步工程工具、Actions、分层与选测。按需运行库的 Miri，PR 采用快速模式，定期运行保留完整规模。

CLI 测试直接复用同版 yuki-platform 的宿主命名与暂存目录。核对工具库边界，保留 Git 钩子现有退出码语义。

## 实施与验收

核对上游 API、示例输出、测试计划与依赖边。保留原本地分包入口，未知包和空选择须明确失败。验证常规和完整计划、基准构建与运行、仓库检查。

## 验证与评审

- macOS arm64。cargo test-plan、cargo verify-changed、cargo quality、cargo dependency-audit、cargo hooks install、cargo provision --miri --cache-info 和 cargo run --locked --release -p cae-bench 通过。计划测试覆盖仅基准、仅工具、单库、多库、全量与空输入。CI 若要求 Miri 却无包则失败，本地无参数仍运行全部库。
- yuki-perf 使用 Apache-2.0，无第三方依赖，仅供合成基准使用。yuki-platform 复用工具链已有版本，不新增运行时依赖。工作区无代理协议调用，未引入相关库。旧通用计时源码、示例和包名已从构建移除，历史数据链接原版。
- 三位实施代理分别处理工作流、快速夹具与文档。两位只读代理检查工具行为、测试与依赖边界，复核通过。已补缓存输出成功路径测试，并修复旧版来源链接。代理模型及推理强度未确认。
- cargo ub-check --quick cae-mesh 的 94 项测试全部通过。独立终审覆盖全部 41 个文件及上游缓存契约，未发现阻塞问题。模型与推理强度未知。
