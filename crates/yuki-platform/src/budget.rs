//! 可共享、可取消的计算配额。

use std::collections::VecDeque;
use std::error::Error;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(20);

/// 可供并发任务共享的计算配额。
///
/// 请求按进入队列的先后顺序处理。每次请求给出最低和最高额度；轮到请求时，
/// 若可用额度达到最低值，则一次分配 `min(可用额度, 最高额度)`。
#[derive(Clone, Debug)]
pub struct ComputeBudget {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    limit: u32,
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Debug)]
struct State {
    available: Option<u32>,
    next_ticket: u64,
    waiters: VecDeque<u64>,
}

/// 申请配额失败的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BudgetError {
    /// 最低额度为零、最低额度大于最高额度，或最高额度超出总限额。
    InvalidAmount,
    /// 取消回调报告请求已取消。
    Cancelled,
    /// 配额已停用。
    Disabled,
}

impl fmt::Display for BudgetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidAmount => "invalid compute budget amount",
            Self::Cancelled => "compute budget request cancelled",
            Self::Disabled => "compute budget is disabled",
        })
    }
}

impl Error for BudgetError {}

impl ComputeBudget {
    /// 创建总额度为 `limit` 的配额。零额度预算可创建，但无法接受有效请求。
    #[must_use]
    pub fn new(limit: u32) -> Self {
        Self {
            inner: Arc::new(Inner {
                limit,
                state: Mutex::new(State {
                    available: Some(limit),
                    next_ticket: 0,
                    waiters: VecDeque::new(),
                }),
                changed: Condvar::new(),
            }),
        }
    }

    /// 返回预算的总额度。
    #[must_use]
    pub fn limit(&self) -> u32 {
        self.inner.limit
    }

    /// 持续等待额度，直到满足最低额度或取消。
    ///
    /// 取消回调在不持有预算锁时调用，因此可以安全查询或停用同一预算。回调会
    /// 周期性检查；若回调 panic，等待项会从 FIFO 队列中移除并唤醒后续请求。
    pub fn reserve(
        &self,
        min: u32,
        max: u32,
        cancelled: impl Fn() -> bool,
    ) -> Result<ComputePermit, BudgetError> {
        if min == 0 || min > max || max > self.inner.limit {
            return Err(BudgetError::InvalidAmount);
        }

        let mut state = lock(&self.inner.state);
        let mut ticket = state.next_ticket;
        while state.waiters.contains(&ticket) {
            ticket = ticket.wrapping_add(1);
        }
        state.next_ticket = ticket.wrapping_add(1);
        state.waiters.push_back(ticket);
        let mut queued = QueuedWaiter {
            inner: &self.inner,
            ticket,
            active: true,
        };

        loop {
            drop(state);
            let is_cancelled = cancelled();
            state = lock(&self.inner.state);

            let error = if is_cancelled {
                Some(BudgetError::Cancelled)
            } else if state.available.is_none() {
                Some(BudgetError::Disabled)
            } else {
                None
            };
            if let Some(error) = error {
                queued.remove_from(&mut state);
                self.inner.changed.notify_all();
                return Err(error);
            }

            if state.waiters.front() == Some(&ticket)
                && let Some(available) = state.available
                && available >= min
            {
                let granted = available.min(max);
                state.available = Some(available - granted);
                let removed = state.waiters.pop_front();
                debug_assert_eq!(removed, Some(ticket));
                queued.active = false;
                self.inner.changed.notify_all();
                return Ok(ComputePermit {
                    inner: Arc::clone(&self.inner),
                    amount: granted,
                });
            }

            (state, _) = self
                .inner
                .changed
                .wait_timeout(state, CANCEL_POLL_INTERVAL)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// 停用预算并唤醒所有等待者。已发出的凭证仍可正常释放。
    ///
    /// 停用后不会再发放额度；凭证销毁时也不会恢复额度。
    pub fn disable(&self) {
        lock(&self.inner.state).available = None;
        self.inner.changed.notify_all();
    }
}

/// 占用中的额度凭证；可在线程间移动，销毁时自动归还额度。
///
/// 凭证不实现 `Clone`，也不提供手动释放接口，因此同一份额度最多归还一次。
#[derive(Debug)]
pub struct ComputePermit {
    inner: Arc<Inner>,
    amount: u32,
}

impl ComputePermit {
    /// 返回凭证占用的额度。
    #[must_use]
    pub fn amount(&self) -> u32 {
        self.amount
    }
}

impl Drop for ComputePermit {
    fn drop(&mut self) {
        let mut state = lock(&self.inner.state);
        if let Some(available) = &mut state.available {
            *available += self.amount;
        }
        self.inner.changed.notify_all();
    }
}

struct QueuedWaiter<'a> {
    inner: &'a Inner,
    ticket: u64,
    active: bool,
}

impl QueuedWaiter<'_> {
    fn remove_from(&mut self, state: &mut State) {
        if self.active {
            state.waiters.retain(|&ticket| ticket != self.ticket);
            self.active = false;
        }
    }
}

impl Drop for QueuedWaiter<'_> {
    fn drop(&mut self) {
        if self.active {
            let mut state = lock(&self.inner.state);
            self.remove_from(&mut state);
            self.inner.changed.notify_all();
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Instant;

    fn wait_for_waiters(budget: &ComputeBudget, count: usize) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if lock(&budget.inner.state).waiters.len() == count {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::yield_now();
        }
    }

    #[test]
    fn invalid_amounts_are_rejected() {
        let budget = ComputeBudget::new(4);
        assert_eq!(
            budget.reserve(0, 1, || false).err(),
            Some(BudgetError::InvalidAmount)
        );
        assert_eq!(
            budget.reserve(2, 1, || false).err(),
            Some(BudgetError::InvalidAmount)
        );
        assert_eq!(
            budget.reserve(1, 5, || false).err(),
            Some(BudgetError::InvalidAmount)
        );
    }

    #[test]
    fn cancelled_head_is_removed_and_next_fifo_request_proceeds() -> Result<(), Box<dyn Error>> {
        let budget = ComputeBudget::new(2);
        let occupied = budget.reserve(1, 1, || false)?;
        let cancel_head = Arc::new(AtomicBool::new(false));
        let (head_tx, head_rx) = mpsc::channel();
        let (next_tx, next_rx) = mpsc::channel();

        thread::scope(|scope| -> Result<(), Box<dyn Error>> {
            let head_budget = budget.clone();
            let head_flag = Arc::clone(&cancel_head);
            scope.spawn(move || {
                let result = head_budget.reserve(2, 2, || head_flag.load(Ordering::Acquire));
                let _ = head_tx.send(result.map(|permit| permit.amount()));
            });
            assert!(wait_for_waiters(&budget, 1));

            let next_budget = budget.clone();
            scope.spawn(move || {
                let result = next_budget.reserve(1, 1, || false);
                let amount = result.map(|permit| {
                    let amount = permit.amount();
                    drop(permit);
                    amount
                });
                let _ = next_tx.send(amount);
            });
            assert!(wait_for_waiters(&budget, 2));
            cancel_head.store(true, Ordering::Release);
            assert_eq!(
                head_rx.recv_timeout(Duration::from_secs(2))?,
                Err(BudgetError::Cancelled)
            );
            // 第一份凭证仍持有 1 个额度，只有取消队首才允许小请求使用剩余额度。
            assert_eq!(next_rx.recv_timeout(Duration::from_secs(2))?, Ok(1));
            drop(occupied);
            Ok(())
        })
    }

    #[test]
    fn disable_wakes_waiters_and_does_not_restore_released_permits() -> Result<(), Box<dyn Error>> {
        let budget = ComputeBudget::new(1);
        let held = budget.reserve(1, 1, || false)?;
        let (tx, rx) = mpsc::channel();
        let waiting_budget = budget.clone();
        let worker = thread::spawn(move || {
            let result = waiting_budget.reserve(1, 1, || false);
            let _ = tx.send(result.err());
        });
        assert!(wait_for_waiters(&budget, 1));
        budget.disable();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2))?,
            Some(BudgetError::Disabled)
        );
        worker.join().map_err(|_| "budget worker panicked")?;
        drop(held);
        assert_eq!(
            budget.reserve(1, 1, || false).err(),
            Some(BudgetError::Disabled)
        );
        Ok(())
    }

    #[test]
    fn permit_can_move_to_another_thread_and_drop_releases_once() -> Result<(), Box<dyn Error>> {
        let budget = ComputeBudget::new(3);
        let permit = budget.reserve(2, 3, || false)?;
        assert_eq!(permit.amount(), 3);
        let worker = thread::spawn(move || drop(permit));
        worker.join().map_err(|_| "budget worker panicked")?;
        assert_eq!(budget.reserve(3, 3, || false)?.amount(), 3);
        Ok(())
    }

    #[test]
    fn exact_and_elastic_permits_release_capacity_sequentially() -> Result<(), BudgetError> {
        let budget = ComputeBudget::new(4);
        let exact = budget.reserve(2, 2, || false)?;
        let elastic = budget.reserve(1, 3, || false)?;
        assert_eq!(exact.amount(), 2);
        assert_eq!(elastic.amount(), 2);

        assert_eq!(lock(&budget.inner.state).available, Some(0));
        drop(exact);
        assert_eq!(lock(&budget.inner.state).available, Some(2));
        drop(elastic);
        assert_eq!(lock(&budget.inner.state).available, Some(4));
        Ok(())
    }

    #[test]
    fn panicking_cancel_callback_removes_waiter() -> Result<(), Box<dyn Error>> {
        let budget = ComputeBudget::new(1);
        let occupied = budget.reserve(1, 1, || false)?;
        let waiting_budget = budget.clone();
        let worker = thread::spawn(move || {
            let _ = waiting_budget.reserve(1, 1, || panic!("cancel callback panic"));
        });
        assert!(worker.join().is_err());
        assert!(wait_for_waiters(&budget, 0));
        drop(occupied);
        assert_eq!(budget.reserve(1, 1, || false)?.amount(), 1);
        Ok(())
    }
}
