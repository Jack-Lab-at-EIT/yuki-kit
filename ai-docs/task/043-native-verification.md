# 043 · 原生构建互斥与增量检查

- 状态：done
- 依赖：[008](008-compile-database-and-executor.md)
- 创建 / 更新：2026-12-17 / 2026-12-17

## 目标与范围

在 yuki-xtask 中提供按构建目录的互斥、受控并发数计算、基于编译记录的可选 clang-tidy 成功缓存。调用方负责自身工具链、扫描规则、测试调度和资源隔离。见[工程工具](https://github.com/Jack-Lab-at-EIT/yuki-kit/blob/f033bb0848ab08259d03510cb356a28f9a445efa/ai-docs/architecture/yuki-xtask.md)。

## 实施与验收

- 验证同目录互斥、不同目录独立、释放后重入和可用 CPU 上限。
- 验证工具与编译参数、源和头输入、配置、预处理失败、错误及变化中的输入不会错误命中。
- 复用工作区已有 SHA-256，按需提供 POSIX 参数分词，默认依赖不变。

## 验证与评审

2026-12-17，macOS arm64，Rust 1.100.1。cargo test-plan 选择全量。首次测试发现并发子进程启动期间只依赖文件关闭可能延迟解锁，改为构建锁析构时显式解锁，并测试独立子进程竞争。修复独立包测试对工作区 feature 合并的依赖。cargo test --locked -p yuki-xtask --all-features --lib 和 cargo verify-changed 通过。实际 Clang 22.1.7 用例单独运行通过。

分域只读评审使用 gpt-6.1-terra medium。补充进程间锁验证，针对预处理仅保留宏拼写的风险增加宏展开检查，真实 Clang 验证头文件注释变化和动态宏回退。

终审使用 gpt-6.2-sol medium，发现同范围分域检查遗漏的 -o 响应文件和测试夹具缺少源路径问题。已拒绝该输入，补齐夹具与固定 LLVM 环境要求。复验 cargo verify-changed、cargo quality 和 cargo dependency-audit 通过，审计仅有未使用许可白名单等非阻断提示。cargo ub-check 已启动。
