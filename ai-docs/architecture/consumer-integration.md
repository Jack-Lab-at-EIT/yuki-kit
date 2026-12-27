# 消费者迁移

`yuki-agent-core`、`yuki-agent-providers`、`yuki-platform` 和 `yuki-xtask` 从公开上游 [Yuki-Nagori/yuki-kit](https://github.com/Yuki-Nagori/yuki-kit/tree/87d4c45ce5175eebbee6415381dc9d94158e781b) 直接获取。

在消费工作区的 `workspace.dependencies` 中将这四个包的 Git 来源改为以下固定提交，保留所需 feature。成员继续使用 `workspace = true`。

```toml
yuki-agent-core = { git = "https://github.com/Yuki-Nagori/yuki-kit", rev = "87d4c45ce5175eebbee6415381dc9d94158e781b" }
yuki-agent-providers = { git = "https://github.com/Yuki-Nagori/yuki-kit", rev = "87d4c45ce5175eebbee6415381dc9d94158e781b" }
yuki-platform = { git = "https://github.com/Yuki-Nagori/yuki-kit", rev = "87d4c45ce5175eebbee6415381dc9d94158e781b" }
yuki-xtask = { git = "https://github.com/Yuki-Nagori/yuki-kit", rev = "87d4c45ce5175eebbee6415381dc9d94158e781b" }
```

上游 `yuki-agent-providers` 默认启用 `openai` 和 `deepseek`。若消费方使用 `default-features = false`，需显式启用所需协议。

更新锁文件，检查 `cargo metadata --locked` 的来源和 feature，并运行受影响测试。共享 Actions 同样固定到上述提交。`cae-doe`、`cae-fit`、`cae-material`、`cae-mesh`、`cae-post` 由本仓库提供，可分别依赖。

升级时同步检查消费仓的 Git 来源白名单、按提交选测的规则和缓存键。分别核对两个仓库的完整提交，避免将同名仓库视为同一来源。保持 Agent 内核与协议库来自同一提交，以便共享类型。验证失败时一起恢复清单、锁文件、Actions 和调用代码。
