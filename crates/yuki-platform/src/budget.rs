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
}

#[derive(Debug)]
struct State {
    available: Option<u32>,
    waiters: VecDeque<Arc<Waiter>>,
}

#[derive(Debug)]
struct Waiter {
    min: u32,
    changed: Condvar,
}

#[cfg(test)]
thread_local! {
    static WAITERS_CREATED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Waiter {
    fn new(min: u32) -> Arc<Self> {
        #[cfg(test)]
        WAITERS_CREATED.set(WAITERS_CREATED.get() + 1);
        Arc::new(Self {
            min,
            changed: Condvar::new(),
        })
    }
}

impl State {
    // 每个等待项仅对应一个线程。锁内检查和入睡配对，避免把通知发给非队首。
    fn wake_ready_head(&self) {
        if let Some(head) = self.waiters.front()
            && self
                .available
                .is_some_and(|available| available >= head.min)
        {
            head.changed.notify_one();
        }
    }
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
                    waiters: VecDeque::new(),
                }),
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
        self.reserve_inner(min, max, Some(&cancelled))
    }

    /// 无取消源时按 FIFO 等待最低额度，不设置轮询定时器。队列为空且额度足够时直接发放。
    ///
    /// 与 [`Self::reserve`] 共用额度范围和队列。请求无效时返回
    /// [`BudgetError::InvalidAmount`]，等待前或等待期间停用时返回 [`BudgetError::Disabled`]。
    pub fn reserve_blocking(&self, min: u32, max: u32) -> Result<ComputePermit, BudgetError> {
        self.reserve_inner(min, max, None)
    }

    fn reserve_inner(
        &self,
        min: u32,
        max: u32,
        cancelled: Option<&dyn Fn() -> bool>,
    ) -> Result<ComputePermit, BudgetError> {
        if min == 0 || min > max || max > self.inner.limit {
            return Err(BudgetError::InvalidAmount);
        }

        // 先声明排队守卫，让异常退出时先释放锁，再由守卫重新加锁清理。
        let mut queued;
        let mut state = lock(&self.inner.state);
        if cancelled.is_none() && state.waiters.is_empty() {
            let available = state.available.as_mut().ok_or(BudgetError::Disabled)?;
            if *available >= min {
                return Ok(self.grant(available, max));
            }
        }

        // 只要仍在排队，Arc 就保持身份唯一，无须分配或回绕票号。
        queued = QueuedWaiter {
            inner: &self.inner,
            waiter: Waiter::new(min),
            active: true,
        };
        state.waiters.push_back(Arc::clone(&queued.waiter));

        loop {
            let is_cancelled = if let Some(check) = cancelled {
                drop(state);
                let result = check();
                state = lock(&self.inner.state);
                result
            } else {
                false
            };

            let error = if is_cancelled {
                Some(BudgetError::Cancelled)
            } else if state.available.is_none() {
                Some(BudgetError::Disabled)
            } else {
                None
            };
            if let Some(error) = error {
                queued.remove_from(&mut state);
                return Err(error);
            }

            if state
                .waiters
                .front()
                .is_some_and(|head| Arc::ptr_eq(head, &queued.waiter))
                && let Some(available) = state.available.as_mut()
                && *available >= min
            {
                let permit = self.grant(available, max);
                queued.remove_from(&mut state);
                return Ok(permit);
            }

            let changed = &queued.waiter.changed;
            state = if cancelled.is_some() {
                changed
                    .wait_timeout(state, CANCEL_POLL_INTERVAL)
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0
            } else {
                changed
                    .wait(state)
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
            };
        }
    }

    fn grant(&self, available: &mut u32, max: u32) -> ComputePermit {
        let amount = (*available).min(max);
        *available -= amount;
        ComputePermit {
            inner: Arc::clone(&self.inner),
            amount,
        }
    }

    /// 停用预算并唤醒所有等待者。已发出的凭证仍可正常释放。
    ///
    /// 停用后不会再发放额度；凭证销毁时也不会恢复额度。
    pub fn disable(&self) {
        let mut state = lock(&self.inner.state);
        state.available = None;
        for waiter in state.waiters.drain(..) {
            waiter.changed.notify_one();
        }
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
            state.wake_ready_head();
        }
    }
}

struct QueuedWaiter<'a> {
    inner: &'a Inner,
    waiter: Arc<Waiter>,
    active: bool,
}

impl QueuedWaiter<'_> {
    fn remove_from(&mut self, state: &mut State) {
        self.active = false;
        if let Some(index) = state
            .waiters
            .iter()
            .position(|item| Arc::ptr_eq(item, &self.waiter))
        {
            state.waiters.remove(index);
            if index == 0 {
                state.wake_ready_head();
            }
        }
    }
}

impl Drop for QueuedWaiter<'_> {
    fn drop(&mut self) {
        if self.active {
            let mut state = lock(&self.inner.state);
            self.remove_from(&mut state);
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
    fn uncontended_blocking_requests_skip_waiter_creation() -> Result<(), BudgetError> {
        let budget = ComputeBudget::new(4);
        // 用可取消请求校验计数器，并预热队列的底层存储。
        let held = budget.reserve(1, 1, || false)?;
        let before = WAITERS_CREATED.get();
        assert!(before > 0);
        for _ in 0..64 {
            assert_eq!(budget.reserve_blocking(2, 4)?.amount(), 3);
        }
        drop(held);
        assert_eq!(budget.reserve_blocking(4, 4)?.amount(), 4);
        budget.disable();
        assert_eq!(
            budget.reserve_blocking(1, 1).err(),
            Some(BudgetError::Disabled)
        );
        assert_eq!(WAITERS_CREATED.get(), before);
        Ok(())
    }

    #[test]
    fn blocking_request_cannot_take_capacity_ahead_of_larger_head() -> Result<(), Box<dyn Error>> {
        let budget = ComputeBudget::new(3);
        let held = budget.reserve_blocking(1, 1)?;
        let (tx, rx) = mpsc::channel();
        let mut workers = Vec::new();
        for amount in [3, 1] {
            let waiting = budget.clone();
            let tx = tx.clone();
            workers.push(thread::spawn(move || {
                let _ = tx.send(waiting.reserve_blocking(amount, amount));
            }));
            assert!(wait_for_waiters(&budget, workers.len()));
        }
        drop(held);
        let head = rx.recv_timeout(Duration::from_secs(2))??;
        assert_eq!(head.amount(), 3);
        drop(head);
        assert_eq!(rx.recv_timeout(Duration::from_secs(2))??.amount(), 1);
        for worker in workers {
            worker.join().map_err(|_| "budget worker panicked")?;
        }
        Ok(())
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

        let head_budget = budget.clone();
        let head_flag = Arc::clone(&cancel_head);
        let head = thread::spawn(move || {
            let result = head_budget.reserve(2, 2, || head_flag.load(Ordering::Acquire));
            let _ = head_tx.send(result.map(|permit| permit.amount()));
        });
        assert!(wait_for_waiters(&budget, 1));

        let next_budget = budget.clone();
        let next = thread::spawn(move || {
            let result = next_budget.reserve_blocking(1, 1);
            let _ = next_tx.send(result.map(|permit| permit.amount()));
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
        head.join().map_err(|_| "head worker panicked")?;
        next.join().map_err(|_| "next worker panicked")?;
        Ok(())
    }

    #[test]
    fn grant_wakes_successor_when_capacity_remains() -> Result<(), Box<dyn Error>> {
        let budget = ComputeBudget::new(3);
        let held = budget.reserve_blocking(3, 3)?;
        let (tx, rx) = mpsc::channel();
        let mut workers = Vec::new();
        for max in [2, 3] {
            let waiting = budget.clone();
            let tx = tx.clone();
            workers.push(thread::spawn(move || {
                let _ = tx.send((max, waiting.reserve_blocking(1, max)));
            }));
            assert!(wait_for_waiters(&budget, workers.len()));
        }
        drop(held);
        // 保留首份凭证，确保后继只能靠发放后的余量继续。
        let mut permits = Vec::new();
        for _ in 0..2 {
            let (max, permit) = rx.recv_timeout(Duration::from_secs(2))?;
            permits.push((max, permit?));
        }
        permits.sort_by_key(|(max, _)| *max);
        assert_eq!(permits[0].1.amount(), 2);
        assert_eq!(permits[1].1.amount(), 1);
        for worker in workers {
            worker.join().map_err(|_| "budget worker panicked")?;
        }
        Ok(())
    }

    #[test]
    fn non_head_cancellation_preserves_fifo_after_release() -> Result<(), Box<dyn Error>> {
        let budget = ComputeBudget::new(1);
        let held = budget.reserve_blocking(1, 1)?;
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut workers = Vec::new();
        for id in 0..3 {
            let waiting = budget.clone();
            let cancel = cancel.clone();
            let tx = tx.clone();
            workers.push(thread::spawn(move || {
                let result = if id == 1 {
                    waiting.reserve(1, 1, || cancel.load(Ordering::Acquire))
                } else {
                    waiting.reserve_blocking(1, 1)
                };
                // 发送完成前保持凭证，避免线程调度改变观测顺序。
                let _ = tx.send((
                    id,
                    result.as_ref().map(ComputePermit::amount).map_err(|e| *e),
                ));
            }));
            assert!(wait_for_waiters(&budget, id + 1));
        }
        cancel.store(true, Ordering::Release);
        let timeout = Duration::from_secs(2);
        assert_eq!(rx.recv_timeout(timeout)?, (1, Err(BudgetError::Cancelled)));
        drop(held);
        assert_eq!(rx.recv_timeout(timeout)?, (0, Ok(1)));
        assert_eq!(rx.recv_timeout(timeout)?, (2, Ok(1)));
        for worker in workers {
            worker.join().map_err(|_| "budget worker panicked")?;
        }
        assert_eq!(lock(&budget.inner.state).available, Some(1));
        Ok(())
    }

    #[test]
    fn cancellation_can_disable_the_same_budget() {
        let budget = ComputeBudget::new(1);
        let result = budget.reserve(1, 1, || {
            budget.disable();
            true
        });
        assert_eq!(result.err(), Some(BudgetError::Cancelled));
        assert_eq!(
            budget.reserve_blocking(1, 1).err(),
            Some(BudgetError::Disabled)
        );
    }

    #[test]
    fn disable_wakes_waiters_and_does_not_restore_released_permits() -> Result<(), Box<dyn Error>> {
        let budget = ComputeBudget::new(1);
        let held = budget.reserve(1, 1, || false)?;
        let (tx, rx) = mpsc::channel();
        let mut workers = Vec::new();
        for blocking in [true, false, true] {
            let waiting_budget = budget.clone();
            let tx = tx.clone();
            workers.push(thread::spawn(move || {
                let result = if blocking {
                    waiting_budget.reserve_blocking(1, 1)
                } else {
                    waiting_budget.reserve(1, 1, || false)
                };
                let _ = tx.send(result.err());
            }));
        }
        assert!(wait_for_waiters(&budget, workers.len()));
        budget.disable();
        for worker in workers {
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(2))?,
                Some(BudgetError::Disabled)
            );
            worker.join().map_err(|_| "budget worker panicked")?;
        }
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
        let elastic = budget.reserve_blocking(1, 3)?;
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
