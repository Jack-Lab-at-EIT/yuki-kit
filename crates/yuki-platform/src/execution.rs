//! 只依赖标准库的有界后台执行器。
//!
//! 容量统计排队和执行中的作业。完成回执在容量归还后执行，仍占用 worker。
//! 作业 panic 在 unwind 构建中会被隔离；`panic = "abort"` 构建无法恢复进程。
use std::any::Any;
use std::cell::Cell;
use std::collections::VecDeque;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const WORKER_IDLE_TIMEOUT: Duration = Duration::from_millis(100);

// 回执由工作闭包在当前 worker 上生成并交付，不再跨线程转移。
type Delivery = Box<dyn FnOnce()>;
type PanicPayload = Box<dyn Any + Send + 'static>;

struct Job {
    work: Box<dyn FnOnce() -> Option<Delivery> + Send>,
    failed: Option<Box<dyn FnOnce() + Send>>,
}

impl Job {
    fn new(work: impl FnOnce() + Send + 'static) -> Self {
        Self {
            work: Box::new(move || {
                work();
                None
            }),
            failed: None,
        }
    }
}

/// 作业发生了可捕获的 panic。业务错误仍由作业自身的返回值表示。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobPanicked;

impl std::fmt::Display for JobPanicked {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("executor job panicked")
    }
}

impl std::error::Error for JobPanicked {}

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    workers: usize,
    idle_workers: usize,
    outstanding: usize,
    closed: bool,
}

struct Shared {
    name: String,
    workers: usize,
    capacity: usize,
    state: Mutex<State>,
    work_available: Condvar,
    drained: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

thread_local! {
    static CURRENT_EXECUTOR: Cell<*const Shared> = const { Cell::new(std::ptr::null()) };
}

struct WorkerMarker(*const Shared);

impl WorkerMarker {
    fn enter(shared: &Shared) -> Self {
        let identity = std::ptr::from_ref(shared);
        CURRENT_EXECUTOR.with(|current| current.set(identity));
        Self(identity)
    }
}

impl Drop for WorkerMarker {
    fn drop(&mut self) {
        CURRENT_EXECUTOR.with(|current| {
            if current.get() == self.0 {
                current.set(std::ptr::null());
            }
        });
    }
}

/// 一个有界、非阻塞准入的后台执行器。
///
/// 空闲 worker 短暂等待新作业，持续空闲后自动退出。调用方可用
/// [`close_and_wait`](Self::close_and_wait) 立即唤醒空闲 worker，并等待已接受作业完成。
pub struct Executor {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Executor {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Executor")
            .field("name", &self.shared.name)
            .field("workers", &self.shared.workers)
            .field("capacity", &self.shared.capacity)
            .finish_non_exhaustive()
    }
}

impl Executor {
    /// 创建执行器；worker 数与总在途容量都必须大于零。
    pub fn new(name: impl Into<String>, workers: usize, capacity: usize) -> io::Result<Self> {
        let name = name.into();
        if name.as_bytes().contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "executor thread name must not contain NUL",
            ));
        }
        if workers == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "executor worker count must be positive",
            ));
        }
        if capacity == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "executor capacity must be positive",
            ));
        }
        Ok(Self {
            shared: Arc::new(Shared {
                name,
                workers,
                capacity,
                state: Mutex::new(State::default()),
                work_available: Condvar::new(),
                drained: Condvar::new(),
            }),
        })
    }

    /// 提交无 panic 回执的作业。
    pub fn submit(&self, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
        self.submit_job(Job::new(work), start_worker)
    }

    /// 提交作业；若作业 panic，在 unwind 构建中运行一次失败回调。
    ///
    /// 准入被拒绝或新 worker 启动失败时，作业和失败回调都不会运行。
    /// 工作与失败回调均占用容量。收到回执即需续交时使用 [`Self::submit_with_completion`]。
    pub fn submit_reported(
        &self,
        work: impl FnOnce() + Send + 'static,
        failed: impl FnOnce() + Send + 'static,
    ) -> io::Result<()> {
        self.submit_job(
            Job {
                failed: Some(Box::new(failed)),
                ..Job::new(work)
            },
            start_worker,
        )
    }

    /// 工作返回并归还容量后，在同一 worker 上、执行器锁外交付一次结果。
    ///
    /// 在 unwind 构建中，工作 panic 会交付 [`JobPanicked`]，回执自身 panic 不会终止
    /// worker。回执可再次提交，但不预留容量，其他提交仍可先占用空位。
    /// [`Self::close_and_wait`] 会等待已接受的工作与回执结束。回执内不能等待
    /// 本执行器排空，也应避免阻塞等待需要同一 worker 执行的后续工作。
    ///
    /// # Errors
    ///
    /// 容量已满返回 [`io::ErrorKind::WouldBlock`]，已关闭返回 [`io::ErrorKind::BrokenPipe`]。
    /// 创建 worker 失败时返回系统错误。提交失败时工作与回执均不会执行。
    ///
    /// # Examples
    ///
    /// ```
    /// use yuki_platform::execution::Executor;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let executor = Executor::new("example", 1, 1)?;
    /// let (send, receive) = std::sync::mpsc::channel();
    /// executor.submit_with_completion(|| 42, move |result| {
    ///     let _ = send.send(result);
    /// })?;
    /// let value = receive.recv()??;
    /// assert_eq!(value, 42);
    /// executor.submit(|| {})?;
    /// executor.close_and_wait()?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn submit_with_completion<T: 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        complete: impl FnOnce(Result<T, JobPanicked>) + Send + 'static,
    ) -> io::Result<()> {
        self.submit_job(
            Job {
                work: Box::new(move || {
                    let result = catch_unwind(AssertUnwindSafe(work)).map_err(|payload| {
                        discard_panic_payload(payload);
                        JobPanicked
                    });
                    Some(Box::new(move || complete(result)))
                }),
                failed: None,
            },
            start_worker,
        )
    }

    fn submit_job(&self, job: Job, start: fn(Arc<Shared>) -> io::Result<()>) -> io::Result<()> {
        let mut state = self.shared.lock();
        if state.closed {
            drop(state);
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "background executor closed",
            ));
        }
        if state.outstanding >= self.shared.capacity {
            drop(state);
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "background capacity exhausted",
            ));
        }

        state.queue.push_back(job);
        state.outstanding += 1;
        if state.queue.len() > state.idle_workers && state.workers < self.shared.workers {
            let shared = Arc::clone(&self.shared);
            state.workers += 1;
            if let Err(error) = start(shared) {
                state.workers -= 1;
                state.outstanding -= 1;
                // Job 析构可能重入执行器，先回滚并释放锁，再销毁未启动作业。
                let unstarted = state.queue.pop_back();
                drop(state);
                drop(unstarted);
                return Err(error);
            }
        }
        if state.idle_workers != 0 {
            self.shared.work_available.notify_one();
        }
        Ok(())
    }

    /// 关闭新作业准入并等待所有已接受作业完成。
    ///
    /// 从本执行器的 worker 作业中调用会返回 `WouldBlock`，且不关闭执行器，避免等待自己。
    pub fn close_and_wait(&self) -> io::Result<()> {
        let mut state = self.shared.lock();
        let identity = Arc::as_ptr(&self.shared);
        if CURRENT_EXECUTOR.with(|current| current.get() == identity) {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "executor worker cannot wait for itself",
            ));
        }
        state.closed = true;
        self.shared.work_available.notify_all();
        while state.outstanding != 0 || state.workers != 0 {
            state = self
                .shared
                .drained
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        Ok(())
    }
}

fn start_worker(shared: Arc<Shared>) -> io::Result<()> {
    let name = shared.name.clone();
    std::thread::Builder::new()
        .name(name)
        .spawn(move || run_worker(shared, WORKER_IDLE_TIMEOUT))
        .map(drop)
}

fn discard_panic_payload(payload: PanicPayload) {
    // A hostile payload destructor may panic. Try to drop that secondary payload too, but forget
    // a tertiary payload if its destructor panics so hostile payloads cannot recurse forever.
    let secondary = match catch_unwind(AssertUnwindSafe(|| drop(payload))) {
        Ok(()) => return,
        Err(secondary) => secondary,
    };
    if let Err(tertiary) = catch_unwind(AssertUnwindSafe(|| drop(secondary))) {
        std::mem::forget(tertiary);
    }
}

fn discard_caught_panic(result: Result<(), PanicPayload>) {
    if let Err(payload) = result {
        discard_panic_payload(payload);
    }
}

fn run_worker(shared: Arc<Shared>, idle_timeout: Duration) {
    let _marker = WorkerMarker::enter(&shared);
    loop {
        let job = {
            let mut state = shared.lock();
            if state.queue.is_empty() && !state.closed {
                state.idle_workers += 1;
                let (resumed, _) = shared
                    .work_available
                    .wait_timeout_while(state, idle_timeout, |state| {
                        state.queue.is_empty() && !state.closed
                    })
                    .unwrap_or_else(PoisonError::into_inner);
                state = resumed;
                state.idle_workers -= 1;
            }
            let Some(job) = state.queue.pop_front() else {
                state.workers -= 1;
                if state.workers == 0 {
                    shared.drained.notify_all();
                }
                return;
            };
            job
        };
        // 作业和失败回调都在锁外运行；panic 回执本身也不会杀掉 worker。
        let Job { work, failed } = job;
        let delivery = match catch_unwind(AssertUnwindSafe(work)) {
            Ok(delivery) => {
                // 成功时失败回调不会调用，但其捕获值的析构也必须与 worker 隔离。
                if let Some(failed) = failed {
                    discard_caught_panic(catch_unwind(AssertUnwindSafe(|| drop(failed))));
                }
                delivery
            }
            Err(payload) => {
                if let Some(failed) = failed {
                    discard_caught_panic(catch_unwind(AssertUnwindSafe(failed)));
                }
                discard_panic_payload(payload);
                None
            }
        };
        // workers 在回执结束前不会减少，因此外部关闭仍会等待交付和清理。
        shared.lock().outstanding -= 1;
        if let Some(deliver) = delivery {
            discard_caught_panic(catch_unwind(AssertUnwindSafe(deliver)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Executor, Job};
    use std::io;
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    fn no_op() {}

    #[test]
    fn idle_worker_takes_new_job_before_spawning_and_wakes_on_close()
    -> Result<(), Box<dyn std::error::Error>> {
        fn start_long_lived(shared: Arc<super::Shared>) -> io::Result<()> {
            std::thread::Builder::new()
                .spawn(move || super::run_worker(shared, Duration::from_secs(60)))
                .map(drop)
        }

        let executor = Arc::new(Executor::new("reuse-test", 2, 3)?);
        let (first, first_done) = mpsc::channel();
        executor.submit_job(
            Job::new(move || {
                let _ = first.send(std::thread::current().id());
            }),
            start_long_lived,
        )?;
        let limit = Duration::from_secs(2);
        let first_worker = first_done.recv_timeout(limit)?;
        let waiting_since = std::time::Instant::now();
        while executor.shared.lock().idle_workers == 0 {
            assert!(waiting_since.elapsed() < limit, "worker did not park");
            std::thread::sleep(Duration::from_millis(1));
        }
        let (second, second_done) = mpsc::channel();
        executor.submit(move || {
            let _ = second.send(std::thread::current().id());
        })?;
        assert_eq!(second_done.recv_timeout(limit)?, first_worker);

        let mut releases = Vec::new();
        let (started, workers) = mpsc::channel();
        for _ in 0..2 {
            let (release, gate) = mpsc::channel::<()>();
            releases.push(release);
            let started = started.clone();
            executor.submit(move || {
                let _ = started.send(std::thread::current().id());
                let _ = gate.recv();
            })?;
        }
        let first_busy = workers.recv_timeout(limit)?;
        let second_busy = workers.recv_timeout(limit)?;
        assert_ne!(first_busy, second_busy);
        assert!(first_busy == first_worker || second_busy == first_worker);

        let (closed, close_done) = mpsc::channel();
        for _ in 0..2 {
            let executor = Arc::clone(&executor);
            let closed = closed.clone();
            std::thread::spawn(move || {
                let _ = closed.send(executor.close_and_wait());
            });
        }
        drop(releases);
        close_done.recv_timeout(limit)??;
        close_done.recv_timeout(limit)??;
        Ok(())
    }

    #[test]
    fn idle_workers_expire_and_new_work_restarts_them() -> Result<(), Box<dyn std::error::Error>> {
        let executor = Executor::new("idle-expiry-test", 1, 1)?;
        executor.submit(no_op)?;
        let (state, _) = executor
            .shared
            .drained
            .wait_timeout_while(executor.shared.lock(), Duration::from_secs(2), |state| {
                state.workers != 0
            })
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(state.workers, 0);
        assert_eq!(state.idle_workers, 0);
        assert_eq!(state.outstanding, 0);
        drop(state);

        let (finished, done) = mpsc::channel();
        executor.submit(move || {
            let _ = finished.send(());
        })?;
        done.recv_timeout(Duration::from_secs(2))?;
        executor.close_and_wait()?;
        Ok(())
    }

    #[test]
    fn rejects_zero_limits() {
        assert_eq!(
            Executor::new("zero-workers", 0, 1)
                .err()
                .map(|error| error.kind()),
            Some(io::ErrorKind::InvalidInput)
        );
        assert_eq!(
            Executor::new("zero-capacity", 1, 0)
                .err()
                .map(|error| error.kind()),
            Some(io::ErrorKind::InvalidInput)
        );
    }

    #[test]
    fn rejects_nul_in_thread_name() {
        assert_eq!(
            Executor::new("invalid\0thread-name", 1, 1)
                .err()
                .map(|error| error.kind()),
            Some(io::ErrorKind::InvalidInput)
        );
    }

    #[test]
    fn capacity_includes_running_and_queued_work_and_recovers()
    -> Result<(), Box<dyn std::error::Error>> {
        let executor = Executor::new("bounded-test", 1, 2)?;
        let (started, ready) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        executor.submit(move || {
            let _ = started.send(());
            let _ = gate.recv();
        })?;
        ready.recv_timeout(Duration::from_secs(2))?;
        let (finished, done) = mpsc::channel();
        executor.submit(move || {
            let _ = finished.send(());
        })?;
        assert_eq!(
            executor.submit(no_op).err().map(|error| error.kind()),
            Some(io::ErrorKind::WouldBlock)
        );
        release
            .send(())
            .map_err(|error| io::Error::other(error.to_string()))?;
        done.recv_timeout(Duration::from_secs(2))?;
        executor.close_and_wait()?;
        Ok(())
    }

    #[test]
    fn receipt_allows_immediate_resubmission_after_return_or_panic()
    -> Result<(), Box<dyn std::error::Error>> {
        for panics in [false, true] {
            let executor = Executor::new("receipt", 1, 1)?;
            let (started, running) = mpsc::channel();
            let (finish, work_gate) = mpsc::channel();
            let (deliver, receipt) = mpsc::channel();
            let (release, callback_gate) = mpsc::channel();
            executor.submit_with_completion(
                move || {
                    let _ = started.send(());
                    let _ = work_gate.recv();
                    assert!(!panics, "work failure probe");
                    42
                },
                move |result| {
                    let _ = deliver.send(result);
                    let _ = callback_gate.recv();
                },
            )?;
            let timeout = Duration::from_secs(2);
            running.recv_timeout(timeout)?;
            let (rejected, unexpected) = mpsc::channel();
            let error = executor.submit_with_completion(no_op, move |result| {
                let _ = rejected.send(result);
            });
            assert_eq!(
                error.err().map(|e| e.kind()),
                Some(io::ErrorKind::WouldBlock)
            );
            assert_eq!(unexpected.try_recv(), Err(mpsc::TryRecvError::Disconnected));
            finish.send(())?;
            assert_eq!(
                receipt.recv_timeout(timeout)?,
                if panics {
                    Err(super::JobPanicked)
                } else {
                    Ok(42)
                }
            );
            // 回执尚未退出，唯一的 worker 仍在交付。新作业能入队，但也要计入容量。
            let (next, done) = mpsc::channel();
            executor.submit(move || {
                let _ = next.send(());
            })?;
            assert_eq!(
                executor.submit(no_op).err().map(|e| e.kind()),
                Some(io::ErrorKind::WouldBlock)
            );
            release.send(())?;
            done.recv_timeout(timeout)?;
            executor.close_and_wait()?;
        }
        Ok(())
    }

    #[test]
    fn completion_can_reenter_and_its_panic_does_not_strand_the_next_job()
    -> Result<(), Box<dyn std::error::Error>> {
        let executor = Arc::new(Executor::new("reentrant", 1, 1)?);
        let worker = Arc::clone(&executor);
        let (sent, received) = mpsc::channel();
        let (next, done) = mpsc::channel();
        executor.submit_with_completion(no_op, move |_| {
            let close = worker.close_and_wait().map_err(|e| e.kind());
            let submit = worker.submit(move || {
                let _ = next.send(());
            });
            let _ = sent.send((close, submit));
            panic!("completion failure probe");
        })?;
        let (close, submit) = received.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(close, Err(io::ErrorKind::WouldBlock));
        submit?;
        done.recv_timeout(Duration::from_secs(2))?;
        executor.close_and_wait()?;
        Ok(())
    }

    #[test]
    fn shutdown_delivers_accepted_results_and_drains_callbacks()
    -> Result<(), Box<dyn std::error::Error>> {
        let executor = Arc::new(Executor::new("drain", 1, 1)?);
        let (finish, work_gate) = mpsc::channel();
        let (release, callback_gate) = mpsc::channel();
        let (delivered, receipt) = mpsc::channel();
        let (events, order) = mpsc::channel();
        let completed = events.clone();
        executor.submit_with_completion(
            move || {
                let _ = work_gate.recv();
                7
            },
            move |result| {
                let _ = delivered.send(result);
                let _ = callback_gate.recv();
                let _ = completed.send("delivered");
            },
        )?;
        let closing = Arc::clone(&executor);
        let waiter = std::thread::spawn(move || {
            let result = closing.close_and_wait();
            let _ = events.send("closed");
            result
        });
        let timeout = Duration::from_secs(2);
        let shared = &executor.shared;
        let (state, _) = shared
            .work_available
            .wait_timeout_while(shared.lock(), timeout, |state| !state.closed)
            .map_err(|_| "executor state poisoned")?;
        assert!(state.closed);
        drop(state);
        finish.send(())?;
        assert_eq!(receipt.recv_timeout(timeout)?, Ok(7));
        assert_eq!(
            executor
                .submit_with_completion(no_op, |_| {})
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::BrokenPipe)
        );
        assert_eq!(order.try_recv(), Err(mpsc::TryRecvError::Empty));
        release.send(())?;
        assert_eq!(order.recv_timeout(timeout)?, "delivered");
        assert_eq!(order.recv_timeout(timeout)?, "closed");
        waiter.join().map_err(|_| "close panicked")??;
        Ok(())
    }

    #[test]
    fn legacy_failure_callback_still_counts_toward_capacity()
    -> Result<(), Box<dyn std::error::Error>> {
        let executor = Executor::new("legacy", 1, 1)?;
        let (report, receipt) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        executor.submit_reported(
            || panic!("work failure probe"),
            move || {
                let _ = report.send(());
                let _ = gate.recv();
            },
        )?;
        receipt.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(
            executor.submit(no_op).err().map(|e| e.kind()),
            Some(io::ErrorKind::WouldBlock)
        );
        release.send(())?;
        executor.close_and_wait()?;
        Ok(())
    }

    #[test]
    fn panic_is_reported_and_worker_runs_following_job() -> Result<(), Box<dyn std::error::Error>> {
        let executor = Executor::new("panic-test", 1, 2)?;
        let (failed, failure) = mpsc::channel();
        executor.submit_reported(
            || panic!("worker probe"),
            move || {
                let _ = failed.send(());
            },
        )?;
        failure.recv_timeout(Duration::from_secs(2))?;
        let (sent, received) = mpsc::channel();
        executor.submit(move || {
            let _ = sent.send(());
        })?;
        received.recv_timeout(Duration::from_secs(2))?;
        executor.close_and_wait()?;
        Ok(())
    }

    #[test]
    fn unused_failure_callback_drop_panic_does_not_kill_worker()
    -> Result<(), Box<dyn std::error::Error>> {
        struct PanicOnDrop;
        impl Drop for PanicOnDrop {
            fn drop(&mut self) {
                panic!("unused failure callback destructor probe");
            }
        }

        let executor = Executor::new("callback-drop-test", 1, 2)?;
        let captured = PanicOnDrop;
        executor.submit_reported(no_op, move || drop(captured))?;
        let (sent, received) = mpsc::channel();
        executor.submit(move || {
            let _ = sent.send(());
        })?;
        received.recv_timeout(Duration::from_secs(2))?;
        executor.close_and_wait()?;
        Ok(())
    }

    #[test]
    fn panicking_panic_payload_drop_does_not_kill_worker() -> Result<(), Box<dyn std::error::Error>>
    {
        struct PanicOnDrop(mpsc::Sender<()>);
        impl Drop for PanicOnDrop {
            fn drop(&mut self) {
                let _ = self.0.send(());
                panic!("panic payload destructor probe");
            }
        }

        let executor = Executor::new("panic-payload-drop-test", 1, 2)?;
        let (dropped, drop_received) = mpsc::channel();
        executor.submit(move || std::panic::panic_any(PanicOnDrop(dropped)))?;
        drop_received.recv_timeout(Duration::from_secs(2))?;
        let (finished, finish_received) = mpsc::channel();
        executor.submit(move || {
            let _ = finished.send(());
        })?;
        finish_received.recv_timeout(Duration::from_secs(2))?;
        executor.close_and_wait()?;
        Ok(())
    }

    #[test]
    fn close_drains_accepted_work_and_rejects_new_work() -> Result<(), Box<dyn std::error::Error>> {
        let executor = Arc::new(Executor::new("close-test", 1, 2)?);
        let (release, gate) = mpsc::channel();
        let (sent, received) = mpsc::channel();
        executor.submit(move || {
            let _ = gate.recv();
        })?;
        executor.submit(move || {
            let _ = sent.send(());
        })?;
        let closing = Arc::clone(&executor);
        let waiter = std::thread::spawn(move || closing.close_and_wait());
        release
            .send(())
            .map_err(|error| io::Error::other(error.to_string()))?;
        waiter
            .join()
            .map_err(|_| io::Error::other("shutdown waiter panicked"))??;
        received.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(
            executor.submit(no_op).err().map(|error| error.kind()),
            Some(io::ErrorKind::BrokenPipe)
        );
        Ok(())
    }

    #[test]
    fn worker_cannot_wait_for_itself() -> Result<(), Box<dyn std::error::Error>> {
        let executor = Arc::new(Executor::new("self-wait-test", 1, 1)?);
        let (sent, received) = mpsc::channel();
        let worker_executor = Arc::clone(&executor);
        executor.submit(move || {
            let result = worker_executor.close_and_wait();
            let _ = sent.send(result.map_err(|error| error.kind()));
        })?;
        assert_eq!(
            received.recv_timeout(Duration::from_secs(2))?,
            Err(io::ErrorKind::WouldBlock)
        );
        executor.close_and_wait()?;
        Ok(())
    }

    #[test]
    fn spawn_failure_rolls_back_capacity_and_drops_job_outside_lock()
    -> Result<(), Box<dyn std::error::Error>> {
        struct Reenter(Arc<Executor>, mpsc::Sender<io::Result<()>>);
        impl Drop for Reenter {
            fn drop(&mut self) {
                let result = self.0.submit(no_op);
                let _ = self.1.send(result);
            }
        }

        let executor = Arc::new(Executor::new("spawn-failure-test", 1, 1)?);
        let (sent, received) = mpsc::channel();
        let reenter = Reenter(Arc::clone(&executor), sent);
        let error = executor
            .submit_job(Job::new(move || drop(reenter)), |_| {
                Err(io::Error::other("spawn probe"))
            })
            .err()
            .ok_or_else(|| io::Error::other("spawn failure was ignored"))?;
        assert_eq!(error.to_string(), "spawn probe");
        received.recv_timeout(Duration::from_secs(2))??;
        executor.close_and_wait()?;
        Ok(())
    }

    #[test]
    fn rejected_job_is_dropped_after_releasing_state_lock() -> Result<(), Box<dyn std::error::Error>>
    {
        struct Reenter(Arc<Executor>, mpsc::Sender<Result<(), io::ErrorKind>>);
        impl Drop for Reenter {
            fn drop(&mut self) {
                let result = self.0.submit(no_op);
                let _ = self.1.send(result.map_err(|error| error.kind()));
            }
        }

        let executor = Arc::new(Executor::new("rejected-drop-test", 1, 1)?);
        executor.close_and_wait()?;
        let (sent, received) = mpsc::channel();
        let reenter = Reenter(Arc::clone(&executor), sent);
        assert_eq!(
            executor
                .submit(move || drop(reenter))
                .err()
                .map(|error| error.kind()),
            Some(io::ErrorKind::BrokenPipe)
        );
        assert_eq!(
            received.recv_timeout(Duration::from_secs(2))?,
            Err(io::ErrorKind::BrokenPipe)
        );
        Ok(())
    }

    #[test]
    fn debug_reports_configuration() -> io::Result<()> {
        let executor = Executor::new("debug-test", 3, 7)?;
        let rendered = format!("{executor:?}");
        assert!(rendered.contains("name: \"debug-test\""));
        assert!(rendered.contains("workers: 3"));
        assert!(rendered.contains("capacity: 7"));
        assert!(rendered.contains(".."));
        Ok(())
    }
}
