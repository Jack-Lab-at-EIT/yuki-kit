# cae-bench · 五库性能测试

[实现](../../crates/cae-bench/src/main.rs)是独立二进制，普通依赖五个 CAE 库和上游 [yuki-perf](https://github.com/Yuki-Nagori/yuki-kit/blob/062d71e5af5fd088141829ed5a54e9a0571c85ff/crates/yuki-perf/src/lib.rs)。计算库不依赖计时工具。计时与结果校验由基准调用方负责。

```sh
cargo run --locked --release -p cae-bench
```

每项先校验结果，再预热并测量批均值。P95 描述批均值分布，不能视为单次调用的尾延迟。性能数据不作为 CI 时间门槛。见[输入与历史结果](../benchmark/cae-bench.md)及[性能优化指南](../standards/performance.md)。
