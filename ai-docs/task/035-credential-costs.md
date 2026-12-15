# 035 · 系统凭据的构建和打包成本

- 状态：in-progress
- 依赖：[034](034-agent-context.md)
- 创建 / 更新：2026-12-15 / 2026-12-15

## 目标与范围

同一批次处理 [Linux 链接对照](https://github.com/Jack-Lab-at-EIT/yuki-kit/issues/43)和 [Windows 精确条目](https://github.com/Jack-Lab-at-EIT/yuki-kit/issues/44)。先以 88bec06 为基线，在隔离的 CI runner 使用同一消费程序、锁文件版本、Rust 1.100.1、独立冷构建目录及临时条目。只测合成数据。默认 feature 不增加凭据依赖。

## 实施与验收

- Linux 比较 vendored 和系统 libdbus，固定 crypto-rust，独立验证安装运行、正常会话及无服务。
- Windows 优先停用上游 search，验证双向读写、清理与错误边界。保持 unsafe_code 规则。记录依赖图、冷编译、Release 大小及消费者影响。
- 架构文档记录采用条件，跨仓接入归 Panta 213。

## 验证与评审

- 本地确认 windows-native-keyring-store 1.1.0 的默认 search 可关闭，锁定版本未变，Windows normal/build 去根去重 12 → 7。Panta 88bec06 pin 的 panta-core Windows normal/build 仅该后端引入 regex，criterion 是独立的开发依赖。
- 本地 cargo test-plan、cargo verify-changed 通过。权限拒绝使用 NoStorageAccess 注入测试。临时账号跨版本操作和安装镜像测量由 Credential costs 执行。
