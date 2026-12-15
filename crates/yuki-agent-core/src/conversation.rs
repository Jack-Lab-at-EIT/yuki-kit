//! 仅保存已授权的完整问答。宿主在工作副本上做压缩，成功交付后才提交副本。
use std::collections::VecDeque;

type Exchange = (String, String);

/// 一次硬预算裁剪的计量，不含问答文本。计量单位由宿主的成本函数决定。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BudgetReport {
    /// 本次因预算移除的完整问答数。已有摘要按一对计。
    pub dropped_turns: usize,
    /// 本次移除的问答总成本，溢出时饱和到 usize::MAX。
    pub dropped_cost: usize,
    /// 保留的问答总成本，不超过给定预算。
    pub retained_cost: usize,
    /// 当前窗口内由宿主明确禁止重放的轮数，不含已过期、已裁剪或被摘要替换的问答。
    pub non_replayable_turns: usize,
}

// 空位仍参与 N 轮到期计数，防止裁剪或摘要延长更早内容的授权。
#[derive(Clone)]
enum Slot {
    Replay(Exchange),
    NonReplayable,
    Empty,
}

/// 最近 N 轮中允许复用的内容。N 由宿主的可见历史边界决定。
#[derive(Clone, Default)]
pub struct Conversation<const N: usize> {
    turns: VecDeque<Slot>,
    input_tokens: Option<u64>,
}

impl<const N: usize> Conversation<N> {
    /// 记录成功交付的一轮。不可重放的轮次传 None，仅占用窗口位置。
    /// 用量取最后一次采样的输入，不能传入账单累计值。
    pub fn record(&mut self, exchange: Option<Exchange>, input_tokens: Option<u64>) {
        self.input_tokens = input_tokens;
        self.turns
            .push_back(exchange.map_or(Slot::NonReplayable, Slot::Replay));
        if self.turns.len() > N {
            self.turns.pop_front();
        }
    }

    /// 按发送顺序取得可复用问答和引用摘要，不包含跳过的轮次。
    pub fn history(&self) -> impl DoubleEndedIterator<Item = &(String, String)> {
        self.turns.iter().filter_map(|slot| match slot {
            Slot::Replay(pair) => Some(pair),
            _ => None,
        })
    }

    /// 生成能在硬上限内编码的工作副本。只保留连续的近期完整问答，
    /// 避免超大的已转义回答导致摘要请求本身无法编码。
    #[must_use]
    pub fn bounded(&self, budget: usize, cost: impl Fn(&Exchange) -> usize) -> Self {
        self.bounded_copy(budget, cost, false).0
    }

    /// 返回与 [Self::bounded] 相同的工作副本和本次裁剪统计。不会生成摘要或更改原会话。
    /// 从新到旧对每对可重放问答计量一次，首次超限后连同更早的问答一并移除。
    /// 正常窗口到期不计入裁剪。宿主应在成功交付后再提交工作副本及其统计。
    #[must_use]
    pub fn bounded_with_report(
        &self,
        budget: usize,
        cost: impl Fn(&Exchange) -> usize,
    ) -> (Self, BudgetReport) {
        self.bounded_copy(budget, cost, true)
    }

    fn bounded_copy(
        &self,
        budget: usize,
        cost: impl Fn(&Exchange) -> usize,
        measure_prefix: bool,
    ) -> (Self, BudgetReport) {
        let mut report = BudgetReport::default();
        let mut turns = VecDeque::with_capacity(self.turns.len());
        let mut remaining = Some(budget);
        for slot in self.turns.iter().rev() {
            turns.push_front(match slot {
                Slot::NonReplayable => {
                    report.non_replayable_turns += 1;
                    Slot::NonReplayable
                }
                Slot::Empty => Slot::Empty,
                // 不请求统计时沿用原接口的短路，不再编码超限前缀。
                Slot::Replay(_) if remaining.is_none() && !measure_prefix => Slot::Empty,
                Slot::Replay(pair) => {
                    let amount = cost(pair);
                    remaining = remaining.and_then(|left| left.checked_sub(amount));
                    if remaining.is_some() {
                        report.retained_cost += amount;
                        Slot::Replay(pair.clone())
                    } else {
                        report.dropped_turns += 1;
                        report.dropped_cost = report.dropped_cost.saturating_add(amount);
                        Slot::Empty
                    }
                }
            });
        }
        let copy = Self {
            turns,
            input_tokens: self.input_tokens,
        };
        (copy, report)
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
        let mut slots = self
            .turns
            .iter_mut()
            .filter(|slot| matches!(slot, Slot::Replay(_)));
        if let Some(first) = slots.next() {
            *first = Slot::Replay(replacement);
        }
        for slot in slots.take(prefix.len() - 1) {
            *slot = Slot::Empty;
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
    fn clipping_below_pressure_is_observable_without_summarizing() {
        const KIB: usize = 1024;
        let mut chat = Conversation::<8>::default();
        for size in [24, 24, 24] {
            chat.record(Some(("q".into(), "a".repeat(size * KIB - 1))), Some(1));
        }
        assert_eq!(
            chat.bounded_with_report(96 * KIB, cost).1.retained_cost,
            72 * KIB
        );
        chat.record(Some(("q".into(), "b".repeat(28 * KIB - 1))), Some(1));
        let (mut copy, report) = chat.bounded_with_report(96 * KIB, cost);
        assert_eq!(
            report,
            BudgetReport {
                dropped_turns: 1,
                dropped_cost: 24 * KIB,
                retained_cost: 76 * KIB,
                non_replayable_turns: 0,
            }
        );
        assert_eq!(
            copy.history().map(cost).collect::<Vec<_>>(),
            [24 * KIB, 24 * KIB, 28 * KIB]
        );
        assert_eq!(
            copy.compact(100, 96 * KIB, cost, |_| Err("unexpected summary")),
            Ok(false)
        );
        assert_eq!(chat.history().map(cost).sum::<usize>(), 100 * KIB);
        assert_eq!(
            copy.bounded_with_report(96 * KIB, cost).1,
            BudgetReport {
                retained_cost: 76 * KIB,
                ..BudgetReport::default()
            }
        );
    }

    #[test]
    fn one_oversized_turn_is_distinct_from_window_expiry() {
        let mut chat = Conversation::<1>::default();
        chat.record(Some(("q".into(), "oversized".into())), None);
        let (copy, report) = chat.bounded_with_report(9, cost);
        assert_eq!(copy.history().count(), 0);
        assert_eq!(
            report,
            BudgetReport {
                dropped_turns: 1,
                dropped_cost: 10,
                ..BudgetReport::default()
            }
        );
        chat.record(Some(("q".into(), "a".into())), None);
        assert_eq!(
            chat.bounded_with_report(9, cost).1,
            BudgetReport {
                retained_cost: 2,
                ..BudgetReport::default()
            }
        );
    }

    #[test]
    fn budget_keeps_exact_fits_and_never_skips_over_an_oversized_turn() {
        let mut chat = Conversation::<4>::default();
        chat.record(Some(("q".into(), "a".into())), None);
        assert_eq!(
            chat.bounded_with_report(2, cost).1,
            BudgetReport {
                retained_cost: 2,
                ..BudgetReport::default()
            }
        );
        chat.record(None, None);
        chat.record(Some(("q".into(), "oversized".into())), None);
        let (mut copy, report) = chat.bounded_with_report(2, cost);
        assert_eq!(
            report,
            BudgetReport {
                dropped_turns: 2,
                dropped_cost: 12,
                retained_cost: 0,
                non_replayable_turns: 1,
            }
        );
        assert_eq!(copy.history().count(), 0);
        let legacy = chat.bounded(2, |pair| {
            assert_eq!(pair.1, "oversized");
            cost(pair)
        });
        assert!(legacy.history().eq(copy.history()));
        let (_, overflow) = chat.bounded_with_report(0, |_| usize::MAX);
        assert_eq!(overflow.dropped_cost, usize::MAX);
        assert_eq!(overflow.dropped_turns, 2);
        for _ in 0..3 {
            copy.record(Some(("q".into(), "a".into())), None);
        }
        assert_eq!(
            copy.bounded_with_report(6, cost).1,
            BudgetReport {
                retained_cost: 6,
                ..BudgetReport::default()
            }
        );
    }

    #[test]
    fn summary_and_non_replayable_slots_are_not_budget_drops() -> Result<(), &'static str> {
        let mut chat = Conversation::<5>::default();
        chat.record(Some(("one".into(), "a".repeat(100))), None);
        chat.record(None, None);
        chat.record(Some(("two".into(), "b".repeat(100))), None);
        for q in ["three", "four"] {
            chat.record(Some((q.into(), "x".into())), Some(80));
        }
        let (mut copy, initial) = chat.bounded_with_report(300, cost);
        assert_eq!(initial.non_replayable_turns, 1);
        assert_eq!(initial.dropped_turns, 0);
        assert_eq!(
            copy.compact(100, 300, cost, |_| Err("cancelled")),
            Err("cancelled")
        );
        assert!(!copy.compact(100, 300, cost, |_| Ok("x".repeat(200)))?);
        assert_eq!(copy.bounded_with_report(300, cost).1, initial);
        assert!(copy.compact(100, 300, cost, |prefix| {
            assert_eq!(
                prefix
                    .iter()
                    .map(|pair| pair.0.as_str())
                    .collect::<Vec<_>>(),
                ["one", "two"]
            );
            Ok("facts".into())
        })?);
        let (mut retained, after) = copy.bounded_with_report(300, cost);
        assert_eq!(after.non_replayable_turns, 1);
        assert_eq!(after.dropped_turns, 0);
        assert_eq!(after.dropped_cost, 0);
        assert!(after.retained_cost < initial.retained_cost);
        retained.record(None, None);
        assert_eq!(
            retained
                .history()
                .map(|pair| pair.0.as_str())
                .collect::<Vec<_>>(),
            ["three", "four"]
        );
        assert_eq!(chat.history().count(), 4);
        Ok(())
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
