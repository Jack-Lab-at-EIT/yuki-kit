//! 作用域墙钟计时和小批量性能测试。每个阶段持有独立计时器，工作线程可在退出后合并快照。
//!
//! ```
//! use test_perf::Timer;
//! let solve = Timer::new();
//! {
//!     let _scope = solve.scope();
//!     std::hint::black_box(42);
//! }
//! assert_eq!(solve.stats().calls, 1);
//! ```
use std::cell::Cell;
use std::hint::black_box;
use std::num::NonZeroUsize;
use std::time::{Duration, Instant};

/// 已结束的作用域统计。计数和总时间分别饱和，嵌套、并行作用域分别累计。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// 已记录的调用数。
    pub calls: u64,
    /// 各次墙钟耗时之和，可能超过实际运行时间。
    pub total: Duration,
}

impl Stats {
    /// 合并互不重复的样本。合并同一快照两次会重复计数。
    #[inline]
    pub fn merge(&mut self, other: Self) {
        self.calls = self.calls.saturating_add(other.calls);
        self.total = self.total.saturating_add(other.total);
    }

    /// 每次调用的平均纳秒数，无样本时返回 None。
    pub fn mean_ns(self) -> Option<f64> {
        if self.calls == 0 {
            None
        } else {
            Some(self.total.as_nanos() as f64 / self.calls as f64)
        }
    }
}

/// 单线程内可嵌套的计时器。每个工作线程使用自己的实例，不共享锁。
pub struct Timer {
    enabled: bool,
    stats: Cell<Stats>,
}

impl Default for Timer {
    fn default() -> Self {
        Self::new()
    }
}

impl Timer {
    /// 创建已开启的空计时器。
    #[inline]
    pub fn new() -> Self {
        Self::with_enabled(true)
    }

    /// 关闭时不读取时钟，不更新统计。开关在构造时确定。
    #[inline]
    pub fn with_enabled(enabled: bool) -> Self {
        Self {
            enabled,
            stats: Cell::default(),
        }
    }

    /// 从现在计时至守卫析构，包含子作用域。用具名绑定保留守卫。
    #[inline]
    pub fn scope(&self) -> Scope<'_> {
        Scope {
            timer: self,
            start: self.enabled.then(Instant::now),
        }
    }

    /// 只在整批前后读钟，按操作次数累计，包含输出析构成本。关闭后仍执行所有操作。
    /// 闭包 panic 时不提交未完成的批次，已结束的内部作用域不受影响。
    #[inline]
    pub fn batch<T>(&self, iterations: NonZeroUsize, mut op: impl FnMut() -> T) {
        if self.enabled {
            let total = timed(iterations, &mut op);
            self.record(iterations.get() as u64, total);
        } else {
            run(iterations, &mut op);
        }
    }

    #[inline]
    fn record(&self, calls: u64, total: Duration) {
        let mut stats = self.stats.get();
        stats.merge(Stats { calls, total });
        self.stats.set(stats);
    }

    /// 返回累计快照，不包含仍活动的作用域。
    pub fn stats(&self) -> Stats {
        self.stats.get()
    }

    /// 取出统计并清零。独占借用保证没有活动守卫。
    pub fn take(&mut self) -> Stats {
        self.stats.take()
    }
}

/// 正常退出、提前返回或 panic 展开时记录一次。中止进程无法记录。
#[must_use = "请将守卫绑定到局部变量，保留至阶段结束"]
pub struct Scope<'a> {
    timer: &'a Timer,
    start: Option<Instant>,
}

impl Drop for Scope<'_> {
    #[inline]
    fn drop(&mut self) {
        if let Some(start) = self.start {
            self.timer.record(1, start.elapsed());
        }
    }
}

/// 21 个批次的单次平均墙钟耗时分布，单位为纳秒。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    /// 批均值升序排列后的第 11 项。
    pub median_ns: f64,
    /// 最近秩法的第 95 百分位，为第 20 项。不能解释为单次请求的尾延迟。
    pub p95_ns: f64,
}

/// 预热一批，再测 21 批，每批执行 iterations 次。输出经过 black_box，
/// 包含结果析构成本。调用方应在闭包内对输入使用 black_box，并在计时前验证结果。
pub fn bench<T>(iterations: NonZeroUsize, mut op: impl FnMut() -> T) -> Report {
    run(iterations, &mut op);
    summarize(
        iterations,
        std::array::from_fn(|_| timed(iterations, &mut op)),
    )
}

/// 对两种实现分别预热一批，再逐轮交替先后顺序。返回值与参数顺序一致。
/// 每个实现都执行 22 批。两者须使用等价输入，调用方负责验证结果。
pub fn compare<A, B>(
    iterations: NonZeroUsize,
    mut a: impl FnMut() -> A,
    mut b: impl FnMut() -> B,
) -> [Report; 2] {
    run(iterations, &mut a);
    run(iterations, &mut b);
    let mut left = [Duration::ZERO; ROUNDS];
    let mut right = [Duration::ZERO; ROUNDS];
    for i in 0..ROUNDS {
        if i % 2 == 0 {
            right[i] = timed(iterations, &mut b);
            left[i] = timed(iterations, &mut a);
        } else {
            left[i] = timed(iterations, &mut a);
            right[i] = timed(iterations, &mut b);
        }
    }
    [summarize(iterations, left), summarize(iterations, right)]
}

const ROUNDS: usize = 21;

#[inline]
fn run<T>(n: NonZeroUsize, op: &mut impl FnMut() -> T) {
    for _ in 0..n.get() {
        black_box(op());
    }
}

#[inline]
fn timed<T>(n: NonZeroUsize, op: &mut impl FnMut() -> T) -> Duration {
    let start = Instant::now();
    run(n, op);
    start.elapsed()
}

fn summarize(iterations: NonZeroUsize, mut samples: [Duration; ROUNDS]) -> Report {
    let idx = (95 * ROUNDS).div_ceil(100) - 1;
    // 短批次的秒数均为零，只排序定长纳秒字段，避免反复比较和搬移整个 Duration。
    let (median, p95) = if samples.iter().all(|s| s.as_secs() == 0) {
        let mut nanos = samples.map(|s| s.subsec_nanos());
        nanos.sort_unstable();
        (nanos[ROUNDS / 2] as f64, nanos[idx] as f64)
    } else {
        samples.sort_unstable();
        (
            samples[ROUNDS / 2].as_nanos() as f64,
            samples[idx].as_nanos() as f64,
        )
    };
    Report {
        median_ns: median / iterations.get() as f64,
        p95_ns: p95 / iterations.get() as f64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_and_early_exit_are_inclusive() {
        fn fail(timer: &Timer) -> Result<(), ()> {
            let _inner = timer.scope();
            Err(())?;
            Ok(())
        }
        let mut timer = Timer::default();
        let outer = timer.scope();
        assert_eq!(timer.stats().mean_ns(), None);
        assert_eq!(fail(&timer), Err(()));
        let inner = timer.stats();
        assert_eq!(inner.calls, 1);
        drop(outer);
        let both = timer.take();
        assert_eq!(both.calls, 2);
        assert!(both.total >= inner.total);
        assert_eq!(timer.stats(), Stats::default());
        let disabled = Timer::with_enabled(false);
        assert_eq!(fail(&disabled), Err(()));
        assert_eq!(disabled.stats(), Stats::default());
    }

    #[test]
    fn independent_workers_and_saturation() {
        let mut stats = Stats::default();
        std::thread::scope(|s| {
            let workers = [2, 3].map(|count| {
                s.spawn(move || {
                    let timer = Timer::new();
                    for _ in 0..count {
                        drop(timer.scope());
                    }
                    timer.stats()
                })
            });
            for worker in workers {
                let Ok(sample) = worker.join() else {
                    panic!("计时线程异常退出")
                };
                stats.merge(sample);
            }
        });
        assert_eq!(stats.calls, 5);
        let mut sample = Stats {
            calls: 2,
            total: Duration::from_nanos(3),
        };
        assert_eq!(sample.mean_ns(), Some(1.5));
        let max = Stats {
            calls: u64::MAX,
            total: Duration::MAX,
        };
        sample.merge(max);
        assert_eq!(sample, max);
    }

    #[test]
    fn merging_saturates_calls_and_elapsed_time_independently() {
        let mut count_limited = Stats {
            calls: u64::MAX,
            total: Duration::from_millis(750),
        };
        let mut time_limited = Stats {
            calls: 1,
            total: Duration::MAX,
        };
        let extra = Stats {
            calls: 2,
            total: Duration::from_millis(500),
        };
        count_limited.merge(extra);
        time_limited.merge(extra);
        assert_eq!(count_limited.calls, u64::MAX);
        assert_eq!(count_limited.total, Duration::from_millis(1250));
        assert_eq!(time_limited.calls, 3);
        assert_eq!(time_limited.total, Duration::MAX);
    }

    #[test]
    #[cfg(panic = "unwind")]
    fn unwind_completes_scope() {
        let timer = Timer::new();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = timer.scope();
            timer.batch(NonZeroUsize::MIN, || panic!("模拟失败"));
        }));
        assert!(result.is_err());
        assert_eq!(timer.stats().calls, 1);
    }

    #[test]
    fn batch_counts_operations_and_obeys_switch() -> Result<(), std::num::TryFromIntError> {
        let n = NonZeroUsize::try_from(7)?;
        for enabled in [false, true] {
            let timer = Timer::with_enabled(enabled);
            let mut calls = 0;
            timer.batch(n, || calls += 1);
            assert_eq!(calls, 7);
            assert_eq!(timer.stats().calls, if enabled { 7 } else { 0 });
        }
        Ok(())
    }

    #[test]
    fn long_batches_retain_whole_seconds() {
        let mut samples = std::array::from_fn(|i| Duration::from_nanos(i as u64));
        samples[0] = Duration::from_secs(1);
        samples[1] = Duration::MAX;
        let r = summarize(NonZeroUsize::MIN, samples);
        assert_eq!((r.median_ns, r.p95_ns), (12., 1e9));
    }

    #[test]
    fn comparison_alternates_and_preserves_ranks() -> Result<(), std::num::TryFromIntError> {
        let order = std::cell::RefCell::new(String::new());
        compare(
            NonZeroUsize::MIN,
            || order.borrow_mut().push('a'),
            || order.borrow_mut().push('b'),
        );
        assert_eq!(order.into_inner(), "abba".repeat(11));
        let samples = std::array::from_fn(|i| Duration::from_nanos((21 - i) as u64));
        let report = summarize(NonZeroUsize::try_from(2)?, samples);
        assert_eq!((report.median_ns, report.p95_ns), (5.5, 10.));
        Ok(())
    }

    #[test]
    fn warmup_and_measured_batches() -> Result<(), std::num::TryFromIntError> {
        let mut calls = 0;
        let r = bench(NonZeroUsize::try_from(3)?, || calls += 1);
        assert_eq!(calls, 66);
        assert!(r.p95_ns >= r.median_ns && r.median_ns >= 0.);
        Ok(())
    }
}
