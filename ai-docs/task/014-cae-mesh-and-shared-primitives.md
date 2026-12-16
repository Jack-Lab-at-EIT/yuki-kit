# 014 · 实现 cae-mesh 与通用原语

- 状态：done
- 依赖：[013](013-kit-review-and-reuse.md)
- 创建 / 更新：2026-12-13 / 2026-12-13

## 目标与范围

实现六项共享能力。新增无依赖的 `cae-mesh`，隔离 CAE 算法，不依赖产品和工具。用统一单位的三维 f64 点和零基 u32 四面体索引切片表达输入。实现质量、外边界、截面。通用配额、超时进度放在 yuki-platform，文件集替换放在 yuki-xtask。

## 实施与验收

- 主代理集成工作区、分层与 Miri，负责质量、边界、进程进度。按文件并行委派截面、可取消配额和目录替换。
- 用 Rust 测试验证数值尺度、绕序、拓扑、退化与无效输入、取消、限额归还、超时和发布回退。同步文档、验证和独立评审。
- 按用户补充要求，为四个 crate 按包名建立独立架构页，README 直接链接。入口按当前职责描述，消费者调用点归入接入文档，删除重复专题，来源归入本任务。

## 验证与评审

### 实施结果

参考 Apache-2.0 源码与合成测试。网格算法与通用原语分别覆盖几何、额度和目录事务。网格库以零基切片代替工程 IR，保留来源单元编号，独立注册分层与 Miri。锁文件仅增加本地包，不新增外部依赖。

### 验证

2026-12-13，macOS 27.2.1 arm64，Rust 1.100.1，kit 根目录。下列最终检查退出码均为 0。

| 命令 | 证据 |
| --- | --- |
| `cargo test-plan`、`cargo verify-changed`、`cargo quality` | 四包全量计划及 hooks。初次集成的重命名函数生命周期、测试断言和 Clippy 问题已修复。默认及全 feature 检查通过。 |
| `cargo test --locked -p cae-mesh`、`cargo tree --locked -p cae-mesh -e features` | 16 个单测、1 个文档示例通过。仅工作区本地网格库。 |
| `cargo ub-check` | nightly-2026-11-19 下网格库 16、工具库 32、平台库 26、崩溃集成 1 项通过。初次发现 atan2 末位差异，改用有唯一最差单元的样例，角度容差为 16 倍机器精度的相对误差，重复值与首个错误另做精确断言。 |
| `cargo dependency-audit`、`cargo coverage` | cargo-deny 0.22.3 通过，存在未使用许可项警告。网格库 509/557 行（91.4%），全仓 4330/5392（80.3%），低于 85% 报告基线。 |
| `cargo check --locked --workspace --all-features --tests` 及 `cargo clippy --locked --workspace --all-features --all-targets` | 均追加 `--target x86_64-pc-windows-msvc --target x86_64-unknown-linux-gnu`，Clippy 追加 `-- -D warnings`。编译与静态检查通过，两个目标均未实机运行。 |
| `RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --all-features --no-deps` | 公共文档构建通过。 |


### 评审

由 gpt-6-luna（high）按文件实施，gpt-6.1-terra（medium）分网格、并发与发布、文档与分层只读检查。按反馈以相邻单元最小投影跨度限制截面吸附，补充远端节点及极薄单元用例，对范数平方下溢增加缩放计算。目录发布要求父目录和祖先稳定。Windows 父进程提前退出时，taskkill 可能无法定位后代。

gpt-6.2-sol（medium）对完整差异终审，发现投影端点抵消与极薄四边形极角排序重叠。已改为就近极值点投影和基于原网格边的对角线判定，补充正反端点与极薄四边形用例。终审复核 16 个网格单测和四个 crate 的独立架构入口，未发现其他阻断项。主代理复跑质量入口、Miri、跨目标 Clippy、覆盖率和跨仓对照。全文档相对链接、标题锚点、任务索引和 `git diff HEAD --check` 通过。
