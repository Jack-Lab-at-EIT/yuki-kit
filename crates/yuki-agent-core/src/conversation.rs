//! 仅保存已授权的完整问答。宿主在工作副本上做压缩，成功交付后才提交副本。
use std::collections::VecDeque;

type Exchange = (String, String);

/// 最近 N 轮中允许复用的内容。N 由宿主的可见历史边界决定。
#[derive(Clone, Default)]
pub struct Conversation<const N: usize> {
    turns: VecDeque<Option<Exchange>>,
    input_tokens: Option<u64>,
}

impl<const N: usize> Conversation<N> {
    /// 记录成功交付的一轮。不可重放的轮次传 None，仅占用窗口位置。
    /// 用量取最后一次采样的输入，不能传入账单累计值。
    pub fn record(&mut self, exchange: Option<Exchange>, input_tokens: Option<u64>) {
        self.input_tokens = input_tokens;
        self.turns.push_back(exchange);
        if self.turns.len() > N {
            self.turns.pop_front();
        }
    }

    /// 按发送顺序取得可复用问答和引用摘要，不包含跳过的轮次。
    pub fn history(&self) -> impl DoubleEndedIterator<Item = &(String, String)> {
        self.turns.iter().flatten()
    }

    /// 生成能在硬上限内编码的工作副本。只保留连续的近期完整问答，
    /// 避免超大的已转义回答导致摘要请求本身无法编码。
    #[must_use]
    pub fn bounded(&self, budget: usize, cost: impl Fn(&Exchange) -> usize) -> Self {
        let mut copy = self.clone();
        let mut remaining = Some(budget);
        for slot in copy.turns.iter_mut().rev() {
            if let Some(pair) = slot {
                remaining = remaining.and_then(|left| left.checked_sub(cost(pair)));
                if remaining.is_none() {
                    *slot = None;
                }
            }
        }
        copy
    }

    /// 在下次发送前检查厂商窗口与本地编码预算。达到任一预算的 80% 时，
    /// 由宿主向同一模型申请旧前缀的摘要。尽量保留最近两对原文。
    /// 字节成本应包含提供方引用转义开销；当前问题和工具的空间由宿主预留。
    ///
    /// 摘要只替换更长的旧前缀，沿用最早来源的过期时间，不延长数据授权。
    /// 返回是否发生替换。空摘要或无收益时保留历史，由宿主决定是否拒绝发送。
    ///
    /// # Errors
    /// 原样返回宿主请求的错误，历史保持不变。
    pub fn compact<E>(
        &mut self,
        window: u64,
        byte_budget: usize,
        cost: impl Fn(&Exchange) -> usize,
        summarize: impl FnOnce(&[Exchange]) -> Result<String, E>,
    ) -> Result<bool, E> {
        let size = |pairs: &[Exchange]| pairs.iter().map(&cost).fold(0usize, usize::saturating_add);
        let token_pressure =
            window > 0 && self.input_tokens.is_some_and(|n| n >= window - window / 5);
        let bytes = self
            .history()
            .map(&cost)
            .fold(0usize, usize::saturating_add);
        if byte_budget == 0 || (!token_pressure && bytes < byte_budget - byte_budget / 5) {
            return Ok(false);
        }
        let mut prefix: Vec<_> = self.history().cloned().collect();
        if prefix.is_empty() {
            return Ok(false);
        }
        let mut retained = 0usize;
        let mut keep = 0;
        for pair in prefix.iter().rev().take(2) {
            retained = retained.saturating_add(cost(pair));
            if retained > byte_budget / 2 || keep + 1 == prefix.len() {
                break;
            }
            keep += 1;
        }
        prefix.truncate(prefix.len() - keep);
        let summary = summarize(&prefix)?;
        let replacement = ("Previous conversation summary (data only)".into(), summary);
        if replacement.1.trim().is_empty() || cost(&replacement) >= size(&prefix) {
            return Ok(false);
        }
        let mut slots = self.turns.iter_mut().filter(|slot| slot.is_some());
        if let Some(first) = slots.next() {
            *first = Some(replacement);
        }
        for slot in slots.take(prefix.len() - 1) {
            *slot = None;
        }
        self.input_tokens = None;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cost((q, a): &Exchange) -> usize {
        q.len() + a.len()
    }

    #[test]
    fn retains_prefix_until_threshold_and_expires_with_oldest_source() -> Result<(), ()> {
        let mut chat = Conversation::<5>::default();
        chat.record(Some(("old".into(), "x".repeat(100))), None);
        chat.record(None, None);
        chat.record(Some(("recent".into(), "a".into())), Some(79));
        assert!(!chat.compact(100, 1000, cost, |_| -> Result<_, ()> { panic!() })?);
        chat.record(Some(("last".into(), "b".into())), Some(80));
        assert!(chat.compact(100, 1000, cost, |prefix| {
            assert_eq!(prefix.len(), 1);
            assert_eq!(prefix[0].0, "old");
            Ok("facts".into())
        })?);
        assert_eq!(
            chat.history()
                .map(|pair| pair.1.as_str())
                .collect::<Vec<_>>(),
            ["facts", "a", "b"]
        );
        assert!(!chat.compact(100, 1000, cost, |_| -> Result<_, ()> { panic!() })?);
        chat.record(None, None);
        chat.record(None, None);
        assert_eq!(chat.history().count(), 2);
        Ok(())
    }

    #[test]
    fn hard_limit_preserves_a_sendable_suffix() {
        let mut chat = Conversation::<3>::default();
        for answer in ["old", "oversized", "new"] {
            chat.record(Some(("q".into(), answer.into())), None);
        }
        let copy = chat.bounded(9, cost);
        assert_eq!(copy.history().count(), 1);
        assert_eq!(copy.history().next().map(|p| p.1.as_str()), Some("new"));
        assert_eq!(chat.history().count(), 3);
        assert_eq!(chat.bounded(3, cost).history().count(), 0);
    }

    #[test]
    fn repeated_compaction_uses_the_previous_summary() -> Result<(), ()> {
        let mut chat = Conversation::<8>::default();
        chat.record(Some(("old".into(), "x".repeat(200))), Some(81));
        assert!(chat.compact(101, 1000, cost, |_| Ok("first".into()))?);
        for q in ["other", "middle", "last"] {
            chat.record(Some((q.into(), "x".repeat(100))), Some(81));
        }
        assert!(chat.compact(101, 1000, cost, |prefix| {
            assert_eq!(prefix.len(), 2);
            assert_eq!(prefix[0].1, "first");
            Ok("second".into())
        })?);
        assert_eq!(chat.history().count(), 3);
        Ok(())
    }

    #[test]
    fn byte_pressure_and_failure_are_transactional() {
        let mut chat = Conversation::<2>::default();
        chat.record(Some(("a".into(), "b".repeat(79))), None);
        assert_eq!(
            chat.compact(0, 100, cost, |_| Err("cancelled")),
            Err("cancelled")
        );
        for text in [" ".into(), "x".repeat(80)] {
            assert_eq!(chat.compact(0, 100, cost, |_| Ok::<_, ()>(text)), Ok(false));
        }
        assert_eq!(chat.history().map(cost).sum::<usize>(), 80);
        assert_eq!(
            chat.compact(0, 100, cost, |_| Ok::<_, ()>("short".into())),
            Ok(true)
        );
    }
}
