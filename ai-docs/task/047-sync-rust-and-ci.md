# 047 · 升级 Rust 与上游选测接口

- 状态：done
- 依赖：[046](046-sync-upstream.md)
- 创建 / 更新：2026-12-27 / 2026-12-27

## 目标与范围

固定最新稳定版 Rust 1.101.0，保留 MSRV 1.100。同步上游 yuki-xtask、消费者示例和共享 Actions，覆盖 Dependabot PR #58、#59、#60。CI 选测恢复 ci-check 缓存并使用上游提交差异接口。

## 实施与验收

验证基线至 HEAD 的选择、工作树隔离、无效引用报错和空差异全量回退。保留本地选测语义。检查锁文件、工作流、默认与全 feature、最低版本编译。回退时成组恢复清单、锁文件、调用、工作流和工具链。

## 验证与评审

2026-12-27，macOS arm64。rustup check 确认 stable 为 1.101.0。上游从 e286e61 更新至 87d4c45ce5175eebbee6415381dc9d94158e781b，锁文件同步 yuki-platform、yuki-xtask、libc 0.2.192，新增上游依赖 shlex 2.0.1。未引入原生构建工具或兼容层。

- [#58](https://github.com/Jack-Lab-at-EIT/yuki-kit/pull/58)、[#59](https://github.com/Jack-Lab-at-EIT/yuki-kit/pull/59)、[#60](https://github.com/Jack-Lab-at-EIT/yuki-kit/pull/60) 各 7 项成功、1 项跳过。上游 68cf986 至 87d4c45 的 .github/actions 无差异。三项更新均已覆盖，未操作远端 PR。
- cargo test-plan 选择完整工作区。cargo verify-changed、cargo quality、cargo dependency-audit、actionlint 通过。临时 Git 仓库验证已暂存清单不干扰文档提交、空差异全量回退、无效基线失败。
- cargo +1.100.0 check --locked --workspace --all-targets --all-features 通过。1.101.0 同组检查指定 --target x86_64-pc-windows-msvc 交叉编译通过。未在 Linux、Windows 或托管 CI 运行本分支。
- 两名只读代理（模型与推理强度未知）分别检查选测与测试、依赖与工作流和文档。采纳删除工具链过期任务注释的建议，其他项无发现。
- cargo ub-check 在 nightly-2026-11-19 下 40 项通过。cargo metadata --locked 核实两个上游包使用同一修订。以 HEAD 为基线，CI 选测报告 0 条差异，本地选测报告 14 个变更文件。
- 独立终审代理（模型与推理强度未知）检查完整差异，无新增发现。git diff HEAD --check 通过。
