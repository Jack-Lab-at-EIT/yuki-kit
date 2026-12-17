# 017 · 网格借用输入与选测路径容错

- 状态：done
- 依赖：[016](016-health-cleanup.md)
- 创建 / 更新：2026-12-14 / 2026-12-14

## 目标与范围

更新 [cae-mesh](../architecture/cae-mesh.md) 与 [yuki-xtask](https://github.com/Jack-Lab-at-EIT/yuki-kit/blob/f033bb0848ab08259d03510cb356a28f9a445efa/ai-docs/architecture/yuki-xtask.md)，遵循[验证规范](../standards/validation-and-review.md)。标签和产品选测策略归调用方。

## 实施与验收

保留原有切片调用，新增直接读取带标签单元的入口，验证并行质量、截面及边界一致性。检验极端单元正向、反向与退化。选测保留可识别路径，无法解码时扩大范围并传递 Git 执行错误。

## 验证与评审

2026-12-14，仓库根目录，macOS arm64，Rust 1.100.1。cargo test-plan 选择 cae-mesh、yuki-xtask 和 xtask。cargo verify-changed、cargo quality、cargo ub-check、cargo dependency-audit 均通过。首次格式检查提示导入顺序，已按工作区格式修正。首次 Miri 暴露 atan2 浮点末位差异，改用已有的角度相对误差界，单元编号和半径比仍精确比较。覆盖带标签单元、极端坐标比例、访问器越界及混合编码 Git 路径。未引入依赖，原有切片 API 复用同一实现。

分领域评审发现极端长宽比单元重复顶点误判和截面丢面。已补重复点判定、方向缩放与不同顶点顺序回归。独立终审发现整数坐标共面反例，改用接近零时的浮点展开。复核共面输入的 24 种排列全部拒绝，沿 Z 轴上下移动一个浮点间距后分别只接受 12 种正向排列。最终网格单测 22 项和文档测试通过，复跑增量验证、完整质量检查和 Miri 均通过。其他宿主未在本地执行。
