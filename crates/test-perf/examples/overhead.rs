//! 空操作、读钟、记录与批量计时的分项对照。
use std::{
    collections::BTreeMap,
    hint::black_box,
    num::NonZeroUsize,
    sync::Mutex,
    time::{Duration, Instant},
};
use test_perf::{Timer, bench, compare};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let n = NonZeroUsize::try_from(100_000)?;
    let disabled = Timer::with_enabled(black_box(false));
    let timer = Timer::with_enabled(black_box(true));
    let shared = Mutex::new(BTreeMap::<&str, (u64, Duration)>::new());
    let [empty, off] = compare(
        n,
        || black_box(1),
        || {
            let _guard = disabled.scope();
            black_box(1)
        },
    );
    let clock = bench(n, || {
        let start = Instant::now();
        black_box(1);
        start.elapsed()
    });
    let [local, locked] = compare(
        n,
        || {
            let _guard = timer.scope();
            black_box(1)
        },
        || {
            let start = Instant::now();
            let value = black_box(1);
            let elapsed = start.elapsed();
            let mut table = shared.lock().unwrap_or_else(|e| e.into_inner());
            let slot = table.entry(black_box("work")).or_default();
            slot.0 += 1;
            slot.1 += elapsed;
            value
        },
    );
    let group = NonZeroUsize::try_from(100)?;
    let batches = NonZeroUsize::try_from(n.get() / group)?;
    let batched = Timer::with_enabled(black_box(true));
    let batch = bench(batches, || batched.batch(group, || black_box(1)));
    assert_eq!(disabled.stats().calls, 0);
    assert_eq!(black_box(timer.stats()).calls, 22 * n.get() as u64);
    assert_eq!(black_box(batched.stats()).calls, timer.stats().calls);
    assert_eq!(
        black_box(shared.into_inner().unwrap_or_else(|e| e.into_inner())["work"]).0,
        timer.stats().calls
    );
    for (name, r, size) in [
        ("empty", empty, 1),
        ("disabled", off, 1),
        ("clock", clock, 1),
        ("local", local, 1),
        ("locked", locked, 1),
        ("batch", batch, group.get()),
    ] {
        println!(
            "{name:10} median {:8.3} ns  p95 {:8.3} ns",
            r.median_ns / size as f64,
            r.p95_ns / size as f64
        );
    }
    Ok(())
}
