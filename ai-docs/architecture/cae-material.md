# 材料物性 · cae-material

[`cae-material`](../../crates/cae-material/src/lib.rs) 只依赖 Rust 标准库。材料曲线、流动分析和热分析可以直接传入参数求值，无需构造网格。所有计算使用 `f64`。

| 计算目标 | 接口 | 输入与输出 |
| --- | --- | --- |
| 比热容、导热系数等随温度变化的物性 | [`PropertyTable::value`](../../crates/cae-material/src/table.rs) | 坐标与表中坐标同单位，返回值与物性列同单位 |
| 比热容积分、热膨胀系数积分 | `PropertyTable::integral` | 两个坐标，返回物性单位乘坐标单位 |
| 剪切黏度 | [`CrossWlf`、`ModifiedCross`](../../crates/cae-material/src/viscosity.rs) 的 `viscosity` | K、Pa、s⁻¹ → Pa·s |
| 比容、密度 | [`ModifiedTait`](../../crates/cae-material/src/pvt.rs) 的 `specific_volume`、`density` | K、Pa → m³/kg 或 kg/m³ |

## 物性表

表格借用坐标和值两个切片。两列等长且非空，坐标严格递增，元素须有限。单值常量表允许省略坐标。缺失表和重复坐标的含义由宿主处理。查询命中节点时直接返回原值，区间内线性插值，两侧以端点常量延拓。积分在经过的节点处分段，对梯形端点之和及各段面积之和分别补偿舍入误差，交换上下限改变符号。构造检查 O(n)，端点和表外查询 O(1)，表内查询 O(log n)，跨 k 个内点的积分 O(log n + k)，均不分配堆内存。

比热容以 J/(kg·K) 给出时，沿温度积分得到单位质量焓差 J/kg。线膨胀系数以 1/K 给出时，积分得到无量纲热应变。方向、体积换算和参考温度由宿主选择。用例见[库文档测试](../../crates/cae-material/src/lib.rs)。

## 剪切黏度

两种模型都用 `η = η₀ / (1 + (η₀ γ̇ / τ*)^(1−n))`。Cross-WLF 取 `Δ = T − D₂`，`ln η₀ = ln D₁ − A₁ (Δ − D₃ p) / (A₂ + Δ)`。分母必须为正。Modified Cross 取 `ln η₀ = ln B + Tb/T + D p`。常规尺度直接计算剪切修正。当 η₀ 或剪切比的中间计算超出正规数范围时，在对数域合并各项，保留仍可表示的黏度。

剪切指数满足 `0 < n ≤ 1`。当 n 小于 1 且剪切速率为零时，返回 η₀。当 n 等于 1 时，按幂项恒为 1 的约定返回 η₀/2，包括零剪切点。热力学温度须为正，压力和剪切速率须非负。

## 双域 Modified Tait

温度低于 `b5 + b6 p` 时选固相，高于时选熔体。先计算浮点相变温度，再与 T 比较。相等时由 `TransitionSide::Solid` 或 `TransitionSide::Melt` 明确指定。先计算 `T − b5` 再与 `b6 p` 比较可能因舍入而选中不同的相。

两个 [`TaitBranch`](../../crates/cae-material/src/pvt.rs) 各自提供 b1 至 b4。令 `Δ = T − b5`，零压基准比容为 `b1 + b2 Δ`，压力尺度为 `B = b3 exp(−b4 Δ)`。基准比容乘以 `1 − 0.0894 ln(1 + p/B)` 后，仅固相再加 `b7 exp(b8 Δ − b9 p)`。b7 为零时跳过转变项。密度取最终比容的倒数。

温度须为正，压力非负。相变温度、基准比容、压缩因子和最终比容须为正且有限。模型不会自动换算表压和绝对压力，也不做负压延拓、结晶度混合、剪切限幅或超出拟合区间的物理校验。
