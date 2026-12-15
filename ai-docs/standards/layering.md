# 分层与依赖

- 基础 crate 承接平台或其他可独立维护的原语，优先使用标准库。产品仓可以依赖 kit，kit 禁止依赖任何具体产品。这一约束覆盖普通、构建、开发、可选、目标特定依赖，并按 Cargo 真实包名核对。
- `yuki-*` 承接通用平台与工程能力，`cae-*` 承接与产品无关的 CAE 算法。`yuki-agent-core`、`cae-mesh` 和 `yuki-platform` 同属第一层，互不依赖。网格库只用标准库，平台库按 feature 引入系统绑定。
- 第二层协议库 [`yuki-agent-responses`](../architecture/agent-responses.md) 在工作区内只依赖 `yuki-agent-core`。各平台统一用 `serde_json` 和用于拒绝重复键的 `serde_core` 默认的 `std` 功能处理协议 JSON，沿用工作区版本并按 Apache-2.0 许可使用。内核只依赖标准库，传输与凭据由宿主负责。
- 工程工具 `yuki-xtask` 可依赖 `yuki-platform`。工具只进入开发、检查与构建入口，运行时库的依赖图保持在库层。
- 新 crate 须有明确的独立消费者、维护周期或编译隔离需求。先在现有模块确立可验证的接口，再提交新增包和依赖边的设计。依赖变更说明用途、引入的 feature、目标范围与许可兼容依据。
- 公共接口使用标准库和 kit 自有类型。产品路径、资产格式、错误码、UI 对象以及 C/C++ 绑定类型等由对应边界持有。系统调用放在窄作用域适配内，通过安全 Rust 接口提供。
- feature 默认最小，按能力与目标系统声明可选依赖。凡涉及平台特有行为，记录支持的平台、失败语义和测试入口。使用 `cargo metadata` 检查包名和边，使用 `cargo tree -e features` 核对实际启用的能力。
