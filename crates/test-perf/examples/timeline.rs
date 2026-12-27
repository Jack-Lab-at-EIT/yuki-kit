//! 用相同的三目标输入比较“完整分层后筛首层”和“只求首层”。
//! 时间线只用于定位，最终对照不记录事件。
use cae_doe::pareto::{self, Direction};
use std::{
    hint::black_box,
    num::NonZeroUsize,
    time::{Duration, Instant},
};
use test_perf::{Timer, compare};

const GOALS: [Direction; 3] = [Direction::Minimize; 3];

fn points() -> Vec<f64> {
    let mut x = black_box(37u64);
    (0..2048 * 3)
        .map(|_| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            (x >> 33) as f64
        })
        .collect()
}

fn select(data: &[f64], direct: bool) -> Result<Vec<usize>, pareto::Error> {
    if direct {
        return pareto::front(data, &GOALS);
    }
    let mut ranks = pareto::ranks(data, &GOALS)?;
    let mut used = 0;
    for i in 0..ranks.len() {
        if ranks[i] == 0 {
            ranks[used] = i;
            used += 1;
        }
    }
    ranks.truncate(used);
    Ok(ranks)
}

struct Event {
    name: &'static str,
    start: Duration,
    end: Duration,
    elapsed: Duration,
}

struct Trace {
    origin: Instant,
    events: Vec<Event>,
}

fn stage<T>(trace: &mut Option<Trace>, name: &'static str, op: impl FnOnce() -> T) -> T {
    let Some(trace) = trace else { return op() };
    let timer = Timer::new();
    let start = trace.origin.elapsed();
    let result = {
        let _guard = timer.scope();
        op()
    };
    let end = trace.origin.elapsed();
    trace.events.push(Event {
        name,
        start,
        end,
        elapsed: timer.stats().total,
    });
    result
}

fn workflow(direct: bool, mut trace: Option<Trace>) -> Result<Vec<[f64; 3]>, pareto::Error> {
    let data = stage(&mut trace, "input", points);
    let ids = stage(&mut trace, "select", || select(&data, direct))?;
    let out = stage(&mut trace, "gather", || {
        ids.iter().map(|&i| data.as_chunks::<3>().0[i]).collect()
    });
    if let Some(t) = trace {
        let wall = t.origin.elapsed();
        println!("direct={direct} wall={wall:?}");
        for e in t.events {
            println!(
                "  {:8} {:?} .. {:?}  {:?}  {:.1}%",
                e.name,
                e.start,
                e.end,
                e.elapsed,
                100. * e.elapsed.as_secs_f64() / wall.as_secs_f64().max(f64::MIN_POSITIVE)
            );
        }
    }
    Ok(out)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let trace = || {
        Some(Trace {
            events: Vec::with_capacity(3),
            origin: Instant::now(),
        })
    };
    let data = points();
    let expected = select(&data, false)?;
    assert!(!expected.is_empty());
    assert_eq!(expected, select(&data, true)?);
    assert_eq!(workflow(false, trace())?, workflow(true, trace())?);
    let n = NonZeroUsize::try_from(4)?;
    for full in [false, true] {
        let op = |direct| {
            // 两条路径均包含结果销毁。失败即停止，避免将错误返回时间纳入样本。
            if full {
                drop(black_box(
                    workflow(direct, None).unwrap_or_else(|e| panic!("{e}")),
                ));
            } else {
                drop(black_box(
                    select(black_box(&data), direct).unwrap_or_else(|e| panic!("{e}")),
                ));
            }
        };
        let [a, b] = compare(n, || op(false), || op(true));
        println!(
            "{} median {:.1} -> {:.1} us, batch p95 {:.1} -> {:.1} us",
            if full { "workflow" } else { "select" },
            a.median_ns / 1000.,
            b.median_ns / 1000.,
            a.p95_ns / 1000.,
            b.p95_ns / 1000.
        );
    }
    Ok(())
}
