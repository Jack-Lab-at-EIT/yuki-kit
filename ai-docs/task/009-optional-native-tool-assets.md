# 009 · 可选 LLVM 与 Qt 制品供给

- 状态：in-progress
- 依赖：007
- 创建 / 更新：2026-12-11 / 2026-12-11

## 范围与验收

把 LLVM 22.1.7 与 Qt 6.12.1 官方预编译制品做成独立的 Cargo feature 和显式安装入口，复用 [007 的安装事务](007-tool-install-transaction.md)和现有 `download` feature。默认功能不选择制品；下载或安装须由调用方显式调用。

- 针对 LLVM 和 Qt 分别登记真实消费者、目标平台、固定版本、上游来源、SHA-256、许可与重分发条件。
- LLVM 保留各平台解包、资源定位及裁剪差异；Qt 的组件选择、SDK 布局和运行时部署可由消费仓提供。
- 用缓存命中、损坏缓存、并发安装与三平台最小编译验证各项配置。使用 Panta 已验证的三平台发布包和摘要；记录新增入口与产品构建链分别执行的验证。

性能验收分别记录冷缓存下载字节、解包时间和磁盘占用，以及热缓存命中和最小编译耗时。优先评估上游官方制品，并在锁定版本上核对安装器与组件行为。 [LLVM 发布](https://releases.llvm.org/) · [Qt 官方 CLI](https://doc.qt.io/qt-6/get-and-install-qt-cli.html)

## 实施与来源

- LLVM 22.1.7 使用 LLVM 项目的三份正式宿主制品和发布摘要。Unix 读取 tar.xz，Windows 由 7-Zip 读取 NSIS 载荷。工具链按官方布局完整安装，Panta 默认构建仍管理自己的精简版。重分发按上游发布包所带许可和通知处理。 [官方发布](https://github.com/llvm/llvm-project/releases/tag/llvmorg-22.1.7) · [LLVM 许可](https://llvm.org/LICENSE.txt)
- Qt 6.12.1 使用 Qt 在线仓库中与 Panta 一致的 Base、Declarative、Tools、SVG、SCXML 和 Linux ICU 制品。版本、平台、URL、摘要和解包位置在代码清单中锁定。应用部署由消费者处理，发布时按实际使用的 Qt 模块、工具及第三方组件核对许可。 [Qt 安装 CLI](https://doc.qt.io/qt-6/get-and-install-qt-cli.html) · [Qt 许可](https://doc.qt.io/qt-6/licensing.html)
- Panta 是这两个预设的接入方，安装根供其编译器和 Qt package 解析。两个 feature 可分别启用。显式安装记录归档字节、校验后的下载时间和解包时间，热缓存不重新下载。

## 实际验证

- macOS arm64 下载并校验两个正式预设。LLVM clang++ 22.1.7 完成 C++20 语法检查，Qt 6.12.1 配置、编译、链接并运行最小 CMake 程序，覆盖 Core、Qml、Quick、Svg、StateMachine，`qmlformat --version` 返回 6.12.1。热安装入口分别约 0.77 秒和 0.64 秒，含 Cargo 启动。已安装树分别约 7.4 GiB 和 1.7 GiB。
- 单元夹具覆盖损坏制品、缓存命中、缺失载荷修复、锁内复查与并发安装。独立复核核对 LLVM 三份归档、Qt 十六份归档与 Panta 的摘要完全一致。
- 三宿主正式制品验收由 Scheduled diagnostics 的 `native-assets` 开关触发。常规 PR、主分支与定期诊断维持原有 Rust 检查范围；实际宿主运行结果在验收后登记。
