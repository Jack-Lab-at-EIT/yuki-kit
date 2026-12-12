//! 只依赖标准库的有界后台执行器。
//!
//! 容量统计所有已接受但尚未完成的作业，包括排队和执行中的作业。拒绝准入不会阻塞。
//! 作业 panic 在 unwind 构建中会被隔离；`panic = "abort"` 构建无法恢复进程。
use std::any::Any;
use std::cell::Cell;
use std::collections::VecDeque;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const WORKER_IDLE_TIMEOUT: Duration = Duration::from_millis(100);

type Work = Box<dyn FnOnce() + Send + 'static>;
type PanicPayload = Box<dyn Any + Send + 'static>;

struct Job {
    work: Work,
    failed: Option<Work>,
}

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
        self.submit_job(
            Job {
                work: Box::new(work),
                failed: None,
            },
            start_worker,
        )
    }

    /// 提交作业；若作业 panic，在 unwind 构建中运行一次失败回调。
    ///
    /// 准入被拒绝或新 worker 启动失败时，作业和失败回调都不会运行。
    pub fn submit_reported(
        &self,
        work: impl FnOnce() + Send + 'static,
        failed: impl FnOnce() + Send + 'static,
    ) -> io::Result<()> {
        self.submit_job(
            Job {
                work: Box::new(work),
                failed: Some(Box::new(failed)),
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
        match catch_unwind(AssertUnwindSafe(work)) {
            Ok(()) => {
                // 成功时失败回调不会调用，但其捕获值的析构也必须与 worker 隔离。
                if let Some(failed) = failed {
                    discard_caught_panic(catch_unwind(AssertUnwindSafe(|| drop(failed))));
                }
            }
            Err(payload) => {
                if let Some(failed) = failed {
                    discard_caught_panic(catch_unwind(AssertUnwindSafe(failed)));
                }
                discard_panic_payload(payload);
            }
        }
        let mut state = shared.lock();
        state.outstanding -= 1;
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
            super::Job {
                work: Box::new(move || {
                    let _ = first.send(std::thread::current().id());
                }),
                failed: None,
            },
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
            .submit_job(
                Job {
                    work: Box::new(move || drop(reenter)),
                    failed: None,
                },
                |_| Err(io::Error::other("spawn probe")),
            )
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
