//! 标量样本的等权分位数和直方图。分位数在相邻秩间插值。
//!
//! ```
//! use cae_post::distribution::{histogram, quantiles};
//!
//! let data = [6., 0., 2., 4.];
//! assert_eq!(quantiles(&data, &[0.25, 0.5])?, [1.5, 3.]);
//! assert_eq!(histogram(&data, &[0., 2., 6.])?.counts, [1, 3]);
//! # Ok::<(), cae_post::distribution::Error>(())
//! ```

use crate::blend;
use std::{fmt, num::NonZeroUsize};

/// 输入或分配错误，位置从零开始。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 空样本没有分位数。
    EmptySample,
    /// 样本值非有限。
    NonFiniteSample { index: usize },
    /// 分位概率不在闭区间 [0, 1] 内。
    InvalidProbability { index: usize },
    /// 至少需要两条分箱边界。
    TooFewEdges,
    /// 边界非有限或未严格递增。
    InvalidEdge { index: usize },
    /// 输出或临时空间分配失败。
    Capacity,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySample => f.write_str("empty sample for quantiles"),
            Self::NonFiniteSample { index } => write!(f, "non-finite sample at index {index}"),
            Self::InvalidProbability { index } => write!(f, "invalid probability at index {index}"),
            Self::TooFewEdges => f.write_str("at least two histogram edges required"),
            Self::InvalidEdge { index } => write!(f, "invalid histogram edge at index {index}"),
            Self::Capacity => f.write_str("cannot allocate distribution storage"),
        }
    }
}
impl std::error::Error for Error {}

/// 批量计算排序位置 (n − 1)p 处的线性分位数。不修改输入。
/// 输出保持概率的输入次序，允许重复或空概率列。
///
/// # Errors
/// 拒绝空样本、非法概率及非有限样本。分配失败时返回 [Error::Capacity]。
pub fn quantiles(samples: &[f64], probabilities: &[f64]) -> Result<Vec<f64>, Error> {
    if samples.is_empty() {
        return Err(Error::EmptySample);
    }
    if let Some(index) = probabilities.iter().position(|p| !(0.0..=1.0).contains(p)) {
        return Err(Error::InvalidProbability { index });
    }
    if let Some(index) = samples.iter().position(|x| !x.is_finite()) {
        return Err(Error::NonFiniteSample { index });
    }
    let mut result = Vec::new();
    if probabilities.is_empty() {
        return Ok(result);
    }
    result
        .try_reserve_exact(probabilities.len())
        .map_err(|_| Error::Capacity)?;
    let last = samples.len() - 1;
    let sparse = probabilities.len() <= MAX_SPARSE && samples.len() >= 512;
    let mut scratch = Vec::new();
    let sorted = if sparse && samples.is_sorted_by(|x, y| x.total_cmp(y).is_le()) {
        samples
    } else {
        scratch
            .try_reserve_exact(samples.len())
            .map_err(|_| Error::Capacity)?;
        scratch.extend_from_slice(samples);
        if !sparse {
            scratch.sort_unstable_by(f64::total_cmp);
        } else if scratch.is_sorted_by(|x, y| x.total_cmp(y).is_ge()) {
            scratch.reverse();
        } else {
            select_quantiles(&mut scratch, probabilities);
        }
        &scratch
    };
    for &p in probabilities {
        let rank = last as f64 * p;
        let i = (rank as usize).min(last);
        result.push(if i == last || rank.fract() == 0. {
            sorted[i]
        } else {
            blend(sorted[i], sorted[i + 1], rank.fract())
        });
    }
    Ok(result)
}

const MAX_SPARSE: usize = 8;

fn select_quantiles(values: &mut [f64], probabilities: &[f64]) {
    let last = values.len() - 1;
    // 每个概率最多用到两个秩。只划分含目标秩的区间。
    let mut ranks = [0; 2 * MAX_SPARSE];
    let mut n = 0;
    for &p in probabilities {
        let rank = last as f64 * p;
        let i = (rank as usize).min(last);
        ranks[n] = i;
        n += 1;
        if i < last && rank.fract() != 0. {
            ranks[n] = i + 1;
            n += 1;
        }
    }
    let ranks = &mut ranks[..n];
    ranks.sort_unstable();
    select(values, 0, ranks);
}

// 以目标秩的中位数分区，重复秩由同一次选择确定。
fn select(values: &mut [f64], start: usize, ranks: &[usize]) {
    if ranks.is_empty() {
        return;
    }
    let rank = ranks[ranks.len() / 2];
    let (low, _, high) = values.select_nth_unstable_by(rank - start, f64::total_cmp);
    select(low, start, &ranks[..ranks.partition_point(|&i| i < rank)]);
    select(
        high,
        rank + 1,
        &ranks[ranks.partition_point(|&i| i <= rank)..],
    );
}

/// 每个有限样本恰好计入一个箱或一个越界计数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Histogram {
    /// 按边界顺序排列，各箱左闭右开，最后一箱包含右端点。
    pub counts: Vec<usize>,
    /// 严格小于首边界的样本数。
    pub underflow: usize,
    /// 严格大于末边界的样本数。
    pub overflow: usize,
}

/// 以显式边界统计直方图。空样本的计数均为零，无需预先排序。
///
/// # Errors
/// 先检查至少两条有限且严格递增的边界，再按输入顺序检查样本。
/// 非有限样本或分配失败时不返回部分结果。
pub fn histogram(samples: &[f64], edges: &[f64]) -> Result<Histogram, Error> {
    if edges.len() < 2 {
        return Err(Error::TooFewEdges);
    }
    for (index, &x) in edges.iter().enumerate() {
        if !x.is_finite() || (index > 0 && x <= edges[index - 1]) {
            return Err(Error::InvalidEdge { index });
        }
    }
    let n = edges.len() - 1;
    let mut counts = Vec::new();
    counts.try_reserve_exact(n).map_err(|_| Error::Capacity)?;
    counts.resize(n, 0);
    // 仅在样本足够多时为等宽箱预计算比例。浮点乘法可能把边界附近的值推入邻箱，
    // 候选位置必须用原始边界确认，未命中时仍用二分。
    let width = edges[1] - edges[0];
    let inverse = width.recip();
    let direct = n >= 16
        && samples.len() >= n
        && inverse.is_normal()
        && edges.windows(2).all(|pair| pair[1] - pair[0] == width);
    let mut underflow = 0;
    let mut overflow = 0;
    for (index, &value) in samples.iter().enumerate() {
        if !value.is_finite() {
            return Err(Error::NonFiniteSample { index });
        }
        if value < edges[0] {
            underflow += 1;
        } else if value > edges[n] {
            overflow += 1;
        } else {
            if direct {
                let i = (((value - edges[0]) * inverse) as usize).min(n - 1);
                if edges[i] <= value && (i == n - 1 || value < edges[i + 1]) {
                    counts[i] += 1;
                    continue;
                }
            }
            // 只搜索内部边界，末端点自然归入末箱。
            counts[edges[1..n].partition_point(|&x| x <= value)] += 1;
        }
    }
    Ok(Histogram {
        counts,
        underflow,
        overflow,
    })
}

/// 同 [histogram]，线程预算包括调用线程。小样本或箱数过多时串行处理。
/// 工作线程独立计数，按原样本次序报告错误。线程启动失败时由调用线程处理余下样本。
///
/// # Errors
/// 边界、样本和分配错误与 [histogram] 相同。
pub fn histogram_with_threads(
    samples: &[f64],
    edges: &[f64],
    threads: NonZeroUsize,
) -> Result<Histogram, Error> {
    let workers = histogram_threads(samples.len(), edges.len().saturating_sub(1), threads.get());
    if workers == 1 {
        return histogram(samples, edges);
    }
    parallel_histogram(samples, edges, workers)
}

fn parallel_histogram(samples: &[f64], edges: &[f64], workers: usize) -> Result<Histogram, Error> {
    let count = |part: &[f64], start| {
        histogram(part, edges).map_err(|error| match error {
            Error::NonFiniteSample { index } => Error::NonFiniteSample {
                index: start + index,
            },
            other => other,
        })
    };
    std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        if jobs.try_reserve_exact(workers - 1).is_err() {
            return histogram(samples, edges);
        }
        let block = samples.len() / workers;
        let mut start = 0;
        for _ in 1..workers {
            let part = &samples[start..start + block];
            let Ok(job) =
                std::thread::Builder::new().spawn_scoped(scope, move || count(part, start))
            else {
                break;
            };
            jobs.push(job);
            start += block;
        }
        let mut result = count(&samples[start..], start);
        // 按块顺序收集错误。调用线程处理末块，其错误最后返回。
        for job in jobs {
            let local = job
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
            if let Ok(total) = &mut result {
                total.underflow += local.underflow;
                total.overflow += local.overflow;
                for (sum, value) in total.counts.iter_mut().zip(local.counts) {
                    *sum += value;
                }
            }
        }
        result
    })
}

// 每块至少 64K 样本且平均每箱至少 8 个样本，额外计数最多占 1M 个 usize。
fn histogram_threads(samples: usize, bins: usize, budget: usize) -> usize {
    if bins == 0 {
        return 1;
    }
    budget
        .min(samples / 65_536)
        .min(samples / bins / 8)
        .min(1 + 1_048_576 / bins)
        .max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantile_order_ties_and_extremes() -> Result<(), Error> {
        let x = [8., 0., 2., 2., 4.];
        assert_eq!(
            quantiles(&x, &[1., 0.125, 0., 0.875, 0.5, 0.125])?,
            [8., 1., 0., 6., 2., 1.]
        );
        assert_eq!(quantiles(&[3.], &[0., 0.5, 1.])?, [3.; 3]);
        assert!(quantiles(&[3.], &[])?.is_empty());
        let m = f64::MAX;
        assert_eq!(quantiles(&[-m, m], &[0.5, 0., 1.])?, [0., -m, m]);
        Ok(())
    }

    #[test]
    fn sparse_ranks_match_full_sort_bitwise() -> Result<(), Error> {
        let mut samples: Vec<_> = (0..513)
            .map(|i| [0., -0., 3., -f64::MAX, f64::MAX][i % 5])
            .collect();
        let p = [0.75, 0., 1., 0.25, 0.5, 0.25, 0.501, 0.499, 0.125];
        for mode in 0..3 {
            if mode == 1 {
                samples.sort_unstable_by(f64::total_cmp);
            }
            if mode == 2 {
                samples.reverse();
            }
            let expected = quantiles(&samples, &p)?;
            let actual = quantiles(&samples, &p[..8])?;
            for (x, y) in actual.iter().zip(expected) {
                assert_eq!(x.to_bits(), y.to_bits());
            }
        }
        Ok(())
    }

    #[test]
    fn uniform_bins_confirm_rounded_indices_against_edges() -> Result<(), Error> {
        for width in [
            1.,
            49.,
            f64::from_bits(1),
            f64::from_bits(2042_u64 << 52),
            f64::MAX / 32.,
        ] {
            let edges: Vec<_> = (-20..=20).map(|i| f64::from(i) * width).collect();
            let samples: Vec<_> = edges
                .iter()
                .flat_map(|&x| [x.next_down(), x, x.next_up()])
                .collect();
            let h = histogram(&samples, &edges)?;
            let mut expected = vec![0; 40];
            for &x in &samples[1..samples.len() - 1] {
                expected[edges[1..40].partition_point(|&e| e <= x)] += 1;
            }
            assert_eq!(h.counts, expected);
            assert_eq!((h.underflow, h.overflow), (1, 1));
        }
        Ok(())
    }

    #[test]
    fn histogram_edges_include_rightmost_only() -> Result<(), Error> {
        let edges = [-1., 0., 4., 6.];
        assert_eq!(
            histogram(&[-2., -1., -0., 0., 4., 5., 6., 7.], &edges)?,
            Histogram {
                counts: vec![1, 2, 3],
                underflow: 1,
                overflow: 1
            }
        );
        assert_eq!(histogram(&[], &edges)?.counts, [0, 0, 0]);
        assert_eq!(histogram(&[0., 1.], &[0., 1.])?.counts, [2]);
        Ok(())
    }

    #[test]
    fn parallel_counts_keep_edges_and_first_sample_error() {
        let edges = [-1., 0., 4., 6.];
        let mut samples = [-2., -1., -0., 0., 4., 5., 6., 7., 6., 1.];
        assert_eq!(
            parallel_histogram(&samples, &edges, 3),
            histogram(&samples, &edges)
        );
        samples[5] = f64::NAN;
        samples[7] = f64::INFINITY;
        assert_eq!(
            parallel_histogram(&samples, &edges, 3),
            Err(Error::NonFiniteSample { index: 5 })
        );
        assert_eq!(
            parallel_histogram(&samples, &[0., 0.], 3),
            Err(Error::InvalidEdge { index: 1 })
        );
        assert_eq!(
            histogram_with_threads(&samples, &[], NonZeroUsize::MIN),
            Err(Error::TooFewEdges)
        );
    }

    #[test]
    fn histogram_limits_threads_by_work_and_storage() {
        assert_eq!(histogram_threads(131_071, 64, 4), 1);
        assert_eq!(histogram_threads(131_072, 64, 4), 2);
        assert_eq!(histogram_threads(1_048_576, 64, 3), 3);
        assert_eq!(histogram_threads(1_048_576, 65_536, 4), 2);
        assert_eq!(histogram_threads(usize::MAX, 1_048_577, 8), 1);
        assert_eq!(histogram_threads(24 * 65_536, 64, 20), 20);
        assert_eq!(histogram_threads(24 * 65_536, 64, usize::MAX), 24);
        assert_eq!(histogram_threads(usize::MAX, 65_536, usize::MAX), 17);
        assert_eq!(histogram_threads(usize::MAX, usize::MAX, usize::MAX), 1);
    }

    #[test]
    fn rejects_invalid_inputs_by_original_index() {
        assert_eq!(quantiles(&[], &[0.]), Err(Error::EmptySample));
        for p in [-1., 1.1, f64::NAN] {
            assert_eq!(
                quantiles(&[0.], &[0., p]),
                Err(Error::InvalidProbability { index: 1 })
            );
        }
        let bad = [5., f64::INFINITY];
        assert_eq!(
            quantiles(&bad, &[]),
            Err(Error::NonFiniteSample { index: 1 })
        );
        assert_eq!(
            histogram(&bad, &[0., 1.]),
            Err(Error::NonFiniteSample { index: 1 })
        );
        assert_eq!(histogram(&[], &[0.]), Err(Error::TooFewEdges));
        for x in [0., -1., f64::NAN] {
            assert_eq!(
                histogram(&[], &[0., x]),
                Err(Error::InvalidEdge { index: 1 })
            );
        }
    }
}
