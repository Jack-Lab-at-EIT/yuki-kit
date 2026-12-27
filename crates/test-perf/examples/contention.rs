//! 四线程空操作的吞吐成本。计入线程启动、回收与统计合并，按所有线程的总操作数分摊。
//! 不设同步屏障，实际重叠程度取决于调度。结果不能用于推断单次操作的延迟。
use std::{hint::black_box, num::NonZeroUsize, sync::Mutex, thread, time::Instant};
use test_perf::{Stats, Timer};

const WORKERS: usize = 4;

#[derive(Clone, Copy, Debug)]
enum Mode {
    Shared,
    Local,
    Batch,
}

fn run(mode: Mode, n: NonZeroUsize) -> f64 {
    let shared = Mutex::new(Stats::default());
    let start = Instant::now();
    let mut merged = Stats::default();
    thread::scope(|scope| {
        let workers = [(); WORKERS].map(|_| {
            scope.spawn(|| {
                let timer = Timer::new();
                match mode {
                    Mode::Shared => {
                        for _ in 0..n.get() {
                            let begin = Instant::now();
                            black_box(1);
                            let sample = Stats {
                                calls: 1,
                                total: begin.elapsed(),
                            };
                            shared
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .merge(sample);
                        }
                    }
                    Mode::Local => {
                        for _ in 0..n.get() {
                            let _guard = timer.scope();
                            black_box(1);
                        }
                    }
                    Mode::Batch => timer.batch(n, || {
                        black_box(1);
                    }),
                }
                timer.stats()
            })
        });
        for worker in workers {
            let Ok(stats) = worker.join() else {
                panic!("计时线程异常退出")
            };
            merged.merge(stats);
        }
    });
    merged.merge(shared.into_inner().unwrap_or_else(|e| e.into_inner()));
    let elapsed = start.elapsed();
    assert_eq!(merged.calls, (n.get() * WORKERS) as u64);
    black_box(merged.total);
    elapsed.as_nanos() as f64 / merged.calls as f64
}

fn main() -> Result<(), std::num::TryFromIntError> {
    let n = NonZeroUsize::try_from(100_000)?;
    let modes = [Mode::Shared, Mode::Local, Mode::Batch];
    let mut samples = [[0.; 3]; 15];
    for mode in modes {
        run(mode, n);
    }
    // 每条路径在第一、第二、第三位各执行五次。
    for (round, row) in samples.iter_mut().enumerate() {
        for offset in 0..modes.len() {
            let index = (round + offset) % modes.len();
            row[index] = run(modes[index], n);
        }
    }
    for (i, mode) in modes.into_iter().enumerate() {
        let mut times = samples.map(|row| row[i]);
        times.sort_unstable_by(f64::total_cmp);
        println!("{mode:?} median {:.3} ns/op", times[times.len() / 2]);
    }
    Ok(())
}
