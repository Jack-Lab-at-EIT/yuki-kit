# 035 · 系统凭据的构建和打包成本

- 状态：done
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

### 同机对照

[两平台实测](https://github.com/Jack-Lab-at-EIT/yuki-kit/actions/runs/49560245874)使用 [b14af10 的临时测量脚本](https://github.com/Jack-Lab-at-EIT/yuki-kit/tree/b14af10/.github/credential-costs)，基线 88bec06。Rust 1.100.1，下载预热，禁用增量与编译缓存，独立 target 目录轮换编译同一凭据消费程序。表中依赖只含 normal/build，去根去重。Release 去符号，大小为字节。数据只反映此程序，桌面包由 Panta 213 单独验收。

| runner 与配置 | 依赖 | 三次冷编译（ms） | 中位（ms） | 产物 |
| --- | ---: | --- | ---: | ---: |
| Ubuntu 24.04 vendored | 44 | 19526 / 18045 / 17984 | 18045 | 1477240 |
| Ubuntu 24.04 system | 41 | 12125 / 11923 / 11971 | 11971 | 1264808 |
| Windows 2025 search | 12 | 20002 / 22387 / 18894 | 20002 | 1807872 |
| Windows 2025 精确条目 | 7 | 3730 / 3558 / 3414 | 3558 | 225792 |

- Linux 固定 crypto-rust。系统链接需要 pkg-config 与 libdbus-1-dev，运行增加 libdbus-1.so.3（libdbus-1-3）。两者共有 libgcc_s.so.1、libc.so.6、ld-linux-x86-64.so.2。独立 Ubuntu 24.04 非 root 容器没有开发头文件，使用 dbus-daemon 与 gnome-keyring，在无会话时返回 Unavailable，隔离会话创建、读取、替换与删除均通过。可搬迁分发未承诺管理该共享库，保留 vendored。
- Windows 不再编译 regex 链，精确条目名称和清零实现未改。双向临时写入、读取、替换、交叉删除、缺失、Unicode、无效标识及超长输入均通过。拒绝访问通过注入覆盖，未修改系统权限。默认 feature 无凭据依赖。
- 本次测量结束后移除临时 workflow、脚本和消费程序。保留常规三平台回归。分领域检查核对依赖、上游源码、隔离、脚本与测量范围。模型和推理强度未知。
- 终审核对最终 6 个文件、两平台实测日志与临时文件清理，无新增阻断。复跑 cargo test-plan、cargo verify-changed、git diff 88bec06 --check 通过。Windows 桌面程序体积与打包由 Panta 213 验证，保留 #44 跟踪该项。
