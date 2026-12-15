# 029 · 目录恢复、CTest 分层运行与编译数据库合并

- 状态：done
- 依赖：[027](027-validation-consumers.md)
- 创建 / 更新：2026-12-15 / 2026-12-15

## 范围与验收

在 [yuki-xtask](../architecture/yuki-xtask.md) 内独立实现，不新增依赖。回归参考 Panta 7f089008 的 tests/integration/native.rs 与 crates/panta-build/src/database.rs 场景，不复制产品代码。
- #27 native_test_scope 接收三类输入与产品回调，按层构建并重新枚举，区分空计划、全量回退和各阶段失败。
- #31 directory 在同一写锁和可信私有事务目录内按目标恢复，移动旧树后优先恢复，确认新树已提交后清理，歧义保留并报路径。验证中断、并发与别名。
- #32 compile_database 保留原样读取，新增按输入文件位置绑定目录的读取。验证双库、软链接、同源多配置、Windows 路径和第三处重读。

## 验证与评审

2026-12-15，仓库根，macOS arm64，Rust 1.100.1。cargo test-plan、cargo verify-changed、cargo quality、cargo ub-check（nightly-2026-11-19）、cargo dependency-audit 通过。首次选测与另一个 Cargo 入口并行时，Qt 版本测试运行的 xtask 只返回用法，分开启动后选测与全量复验通过。目录 11 项、编译数据库 12 项、原生选测 6 项通过。目录子进程用指定退出码模拟登记后、旧树移动后和新树就位清理前的中断。

实施代理分别负责 CTest 与编译数据库。分领域只读检查覆盖两个输入协议、回退、分层及文档，另组检查目录恢复和平台行为，指出登记后尚未移动旧树时应核对目标身份。已修复并加入 Unix 替换目标的回归。移除旧随机备份分配器，保留历史备份不作推断。真实产品 runner、生成目录和 CMake/CXX 由下游验收。

各代理模型与推理强度未知。独立终审覆盖 10 个文件，复核了目录身份检查及回归，未新增发现。Windows 创建时间仅为辅助证据，恢复要求可信的独占事务路径。目标平台运行记录见[三平台诊断](https://github.com/Jack-Lab-at-EIT/yuki-kit/actions/runs/49473612128)。
