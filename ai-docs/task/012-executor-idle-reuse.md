# 012 · 有界执行器短时空闲复用

- 状态：done
- 依赖：[008](008-compile-database-and-executor.md)、[011](011-dependency-and-performance-review.md)
- 创建 / 更新：2026-12-12 / 2026-12-12

## 目标与范围

降低间歇性短作业的线程启动与调度成本，覆盖使用共享执行器的实际工作负载。仅调整 yuki-platform 的执行器，SDK 冷安装另外测量。

首次提交仍按需启动，队列清空后 worker 可停驻 100 ms。先唤醒可用 worker，积压超过空闲 worker 数时才启动新线程。停止准入时唤醒空闲线程并排空已接受作业。100 ms 是本次实现采用的保活窗口，在验证过的 1–10 ms 突发间隔上复用，长期空闲仍可回收。

## 实施与验收

- [x] 用相同基准对比排队延迟、提交延迟、工作线程复用与持续吞吐。
- [x] 验证空闲复用、到期回收、按需扩容及关闭清空。保留总在途容量、panic 回执、同 worker 自等待保护和启动失败回滚。
- [x] 跑 Linux 受影响测试并完成独立评审。
- [x] 取得 Miri 和 macOS/Windows 宿主的验证证据。

## 验证与评审

| 日期 | 环境与命令 | 结果 |
| --- | --- | --- |
| 2026-12-12 | Linux x86_64，Rust 1.100.0，基线 `2a104d8`，临时 `rustc -O` 执行器基准 | 复现短间隔任务反复启动线程，候选待比较 |

### Release 对照

Fedora Linux x86_64，Ryzen 7 9700X（8 核 / 16 线程），Rust 1.100.0，使用临时驱动以 `rustc -O` 编译基线 `2a104d8` 与候选。每次新建执行器，按批提交空载短作业并通过通道等待该批完成。预热一轮后采样五轮，记录提交至回调启动的分位数、涉及的 worker ID 数和批次总墙钟。含间隔的场景中总耗时主要是设定的休眠。

| worker / 每批 / 批间隔 | 启动延迟 p95，微秒 | worker ID 数中位数 | 总墙钟中位数，毫秒 |
| --- | ---: | ---: | ---: |
| 1 / 1 / 1 ms，100 批 | 32.7 → 6.1 | 100 → 1 | 107.3 → 105.8 |
| 4 / 4 / 1 ms，100 批 | 30.8 → 4.4 | 190 → 4 | 108.0 → 105.9 |
| 4 / 4 / 10 ms，40 批 | 46.2 → 8.3 | 61 → 4 | 403.9 → 402.5 |
| 4 / 128 / 无间隔，80 批 | 16.9 → 2.4 | 843 → 4 | 9.5 → 5.4 |

另外在 Panta `cf92210` 的临时副本，以锁定版和本地路径覆盖分别构建 `background_execution` Release example，交替运行各三次。50 万三角面、8 个预检请求的整批中位数为 58.06 → 59.14 ms，64 个请求为 442.11 → 427.98 ms。负载包含读取与解析，变化幅度小且方向不一。Panta 的依赖固定值未改。

Linux x86_64 在 kit 根目录运行 `cargo verify-changed`，格式、Clippy 和受影响的全 feature 测试通过。默认 feature 的 `cargo test --locked -p yuki-platform --lib` 通过 23 项。最终用 `rustc --edition=2024 --test crates/yuki-platform/src/execution.rs` 连续运行执行器测试 20 轮，每轮 13 项全通过。独立复审发现回调发送完成信号可能早于容量扣减，已调整测试容量并复验。当前宿主无 `rustup`，`cargo ub-check` 无法启动固定的 Miri nightly。

PR CI 的 Ubuntu、macOS 和 Windows 默认 workspace 测试，以及两个库的全 feature 测试均通过。Ubuntu 的 Miri、格式、Clippy、Git hooks 与依赖审计均通过。 [PR CI](https://github.com/Jack-Lab-at-EIT/yuki-kit/actions/runs/48974192279)
