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
    // 只在校验失败的块内回查原始下标，空概率列也须校验样本。
    for (block, chunk) in samples.chunks(1024).enumerate() {
        if !chunk.iter().fold(true, |valid, x| valid & x.is_finite())
            && let Some(i) = chunk.iter().position(|x| !x.is_finite())
        {
            return Err(Error::NonFiniteSample {
                index: block * 1024 + i,
            });
        }
    }
    let mut result = Vec::new();
    if probabilities.is_empty() {
        return Ok(result);
    }
    result
        .try_reserve_exact(probabilities.len())
        .map_err(|_| Error::Capacity)?;
    let last = samples.len() - 1;
    // 首尾只决定尝试的方向。每块多读一个节点，覆盖跨块相邻对。
    let reverse = samples[0].total_cmp(&samples[last]).is_gt();
    const BLOCK: usize = 256;
    let ordered = samples.len() >= 64
        && (0..last).step_by(BLOCK).all(|start| {
            let chunk = &samples[start..(start + BLOCK + 1).min(samples.len())];
            chunk.windows(2).fold(true, |ok, pair| {
                ok & if reverse {
                    pair[0].total_cmp(&pair[1]).is_ge()
                } else {
                    pair[0].total_cmp(&pair[1]).is_le()
                }
            })
        });
    // 只取端点时，直接归约全序键，省去整列副本并区分正负零。
    if !ordered && probabilities.iter().all(|&p| p == 0. || p == 1.) {
        let (lo, hi) = samples
            .iter()
            .map(|x| ordered_bits(x.to_bits() as i64))
            .fold((i64::MAX, i64::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
        result.extend(
            probabilities
                .iter()
                .map(|&p| f64::from_bits(ordered_bits(if p == 0. { lo } else { hi }) as u64)),
        );
        return Ok(result);
    }
    let mut scratch = Vec::new();
    if !ordered {
        scratch
            .try_reserve_exact(samples.len())
            .map_err(|_| Error::Capacity)?;
        scratch.extend(samples.iter().map(|x| ordered_bits(x.to_bits() as i64)));
        if samples.len() >= 512 && probabilities.len() <= MAX_SPARSE {
            select_quantiles(&mut scratch, probabilities);
        } else {
            scratch.sort_unstable();
        }
    }
    let at = |i: usize| {
        if ordered {
            samples[if reverse { last - i } else { i }]
        } else {
            f64::from_bits(ordered_bits(scratch[i]) as u64)
        }
    };
    for &p in probabilities {
        let rank = last as f64 * p;
        let i = (rank as usize).min(last);
        result.push(if i == last || rank.fract() == 0. {
            at(i)
        } else {
            blend(at(i), at(i + 1), rank.fract())
        });
    }
    Ok(result)
}

// 非负值按原位序排列。负值保留符号位并翻转其余位，与 f64 全序一致。
// 同一变换也能还原原始位，保留正负零。
fn ordered_bits(bits: i64) -> i64 {
    bits ^ ((bits >> 63) & i64::MAX)
}

const MAX_SPARSE: usize = 8;

fn select_quantiles(values: &mut [i64], probabilities: &[f64]) {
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
fn select(values: &mut [i64], start: usize, ranks: &[usize]) {
    if ranks.is_empty() {
        return;
    }
    let rank = ranks[ranks.len() / 2];
    let (low, _, high) = values.select_nth_unstable(rank - start);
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
    // 按全距估算箱号，避免十进制等步长被舍入误差误判为不等宽。
    let inverse = n as f64 / (edges[n] - edges[0]);
    let direct =
        n >= 16 && samples.len() >= n && inverse.is_normal() && near_uniform(edges, inverse);
    let mut underflow = 0;
    let mut overflow = 0;
    // 分块限制偶发越界对后续查找的影响。每块首个异常组起逐项处理，
    // 以原始下标报告首错，下一块重新尝试交错查找。
    let batched = !direct && n >= 64 && samples.len() >= 256;
    let size = if batched { 1024 } else { samples.len().max(1) };
    for (part, chunk) in samples.chunks(size).enumerate() {
        let mut prefix = 0;
        if batched {
            for block in chunk.as_chunks::<4>().0 {
                if !block
                    .iter()
                    .fold(true, |ok, &x| ok & (x >= edges[0]) & (x <= edges[n]))
                {
                    break;
                }
                for bin in locate_four(edges, block) {
                    counts[bin] += 1;
                }
                prefix += 4;
            }
        }
        for (index, &value) in chunk[prefix..].iter().enumerate() {
            if !value.is_finite() {
                return Err(Error::NonFiniteSample {
                    index: part * size + prefix + index,
                });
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
    }
    Ok(Histogram {
        counts,
        underflow,
        overflow,
    })
}

// 每个箱号都在 [bin, bin + size) 内。奇数长度时左半段多保留一个
// 候选，四次查找即可共用步长。只比较内部边界，右端点落入末箱。
fn locate_four(edges: &[f64], values: &[f64; 4]) -> [usize; 4] {
    let mut bins = [0; 4];
    let mut size = edges.len() - 1;
    while size > 1 {
        let step = size / 2;
        for (bin, &value) in bins.iter_mut().zip(values) {
            let mid = *bin + step;
            if edges[mid] <= value {
                *bin = mid;
            }
        }
        size -= step;
    }
    bins
}

// 以箱宽为单位累计边界相对理想位置的偏差。均匀采样时，偏差越大，二分回退越频繁。
// 预算只决定是否尝试估算，实际归箱必须用原边界核实。
fn near_uniform(edges: &[f64], inverse: f64) -> bool {
    let mut remaining = (edges.len() - 1) as f64 / 32.;
    for (i, &edge) in edges.iter().enumerate() {
        remaining -= ((edge - edges[0]) * inverse - i as f64).abs();
        if remaining < 0. {
            return false;
        }
    }
    true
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
    fn endpoint_quantiles_preserve_order_and_signed_zero() -> Result<(), Error> {
        let p = [1., -0., 1., 0.];
        let zeros = quantiles(&[0., -0., 0.], &p)?;
        assert_eq!(
            zeros.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            [0., -0., 0., -0.].map(f64::to_bits)
        );
        let mut x = [1.; 513];
        x[63] = -f64::MAX;
        x[128] = f64::MAX;
        assert_eq!(
            quantiles(&x, &p)?,
            [f64::MAX, -f64::MAX, f64::MAX, -f64::MAX]
        );
        x[512] = f64::NAN;
        assert_eq!(
            quantiles(&x, &p),
            Err(Error::NonFiniteSample { index: 512 })
        );
        Ok(())
    }

    #[test]
    fn integer_keys_preserve_finite_total_order_and_bits() {
        let tiny = f64::from_bits(1);
        let values = [-f64::MAX, -1., -tiny, -0., 0., tiny, 1., f64::MAX];
        let keys = values.map(|x| ordered_bits(x.to_bits() as i64));
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(
            keys.map(|k| ordered_bits(k) as u64),
            values.map(f64::to_bits)
        );
    }

    #[test]
    fn ordered_ranks_preserve_zero_sign_and_check_block_boundaries() -> Result<(), Error> {
        let mut data = vec![-0.; 513];
        data[257..].fill(0.);
        let p = [0., 1., 0.5, 257. / 512., 0.25, 0.75, 1., 0., 0.5];
        for _ in 0..2 {
            let result = quantiles(&data, &p)?;
            assert_eq!(result[2].to_bits(), (-0_f64).to_bits());
            assert_eq!(result[3].to_bits(), 0_f64.to_bits());
            data.reverse();
        }
        data.swap(256, 257);
        assert_eq!(quantiles(&data, &p)?[2].to_bits(), (-0_f64).to_bits());
        let mut invalid = vec![0.; 1026];
        invalid[1024] = f64::INFINITY;
        invalid[1025] = f64::NAN;
        assert_eq!(
            quantiles(&invalid, &[]),
            Err(Error::NonFiniteSample { index: 1024 })
        );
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
    fn near_uniform_bins_check_original_edges_before_counting() -> Result<(), Error> {
        let mut edges: Vec<_> = (0..=64).map(|i| f64::from(i) * 0.1).collect();
        assert!(near_uniform(&edges, 10.));
        // 两个方向的估算误差都应回到真实边界，内部端点划入右箱。
        edges[1] = 0.15;
        edges[63] = 6.25;
        assert!(near_uniform(&edges, 10.));
        let samples: Vec<_> = edges
            .iter()
            .flat_map(|&x| [x.next_down(), x, x.next_up()])
            .collect();
        let mut expected = vec![0; 64];
        for &x in &samples[1..samples.len() - 1] {
            expected[edges[1..64].partition_point(|&edge| edge <= x)] += 1;
        }
        let actual = histogram(&samples, &edges)?;
        assert_eq!(actual.counts, expected);
        assert_eq!((actual.underflow, actual.overflow), (1, 1));
        assert_eq!(parallel_histogram(&samples, &edges, 3)?, actual);
        edges[2..10].iter_mut().for_each(|x| *x += 0.025);
        assert!(!near_uniform(&edges, 10.));
        Ok(())
    }

    #[test]
    fn irregular_bins_match_scalar_search_through_fallback() -> Result<(), Error> {
        for n in [64, 65, 127] {
            let edges: Vec<_> = (0..=n).map(|i| f64::from(i * i)).collect();
            let mut samples: Vec<_> = edges[1..n as usize]
                .iter()
                .cycle()
                .take(89)
                .flat_map(|&x| [x.next_down(), x, x.next_up()])
                .collect();
            let last = f64::from(n * n);
            samples[..4].copy_from_slice(&[last, 0., -0., last]);
            samples.extend([-1., last.next_up(), 1., 0.]);
            let mut expected = vec![0; n as usize];
            for &x in &samples {
                if (0.0..=last).contains(&x) {
                    expected[edges[1..n as usize].partition_point(|&e| e <= x)] += 1;
                }
            }
            let h = histogram(&samples, &edges)?;
            assert_eq!(h.counts, expected);
            assert_eq!((h.underflow, h.overflow), (1, 1));
            samples[257] = f64::NAN;
            samples[259] = f64::INFINITY;
            assert_eq!(
                histogram(&samples, &edges),
                Err(Error::NonFiniteSample { index: 257 })
            );
        }
        Ok(())
    }

    #[test]
    fn irregular_bins_resume_after_outliers_and_report_global_index() -> Result<(), Error> {
        let edges: Vec<_> = (0..=65).map(|i| f64::from(i * i)).collect();
        let mut samples = vec![4.; 2051];
        samples[2] = -1.;
        samples[1023] = 5000.;
        samples[1024] = 4225.;
        samples[2048] = 0.;
        let h = histogram(&samples, &edges)?;
        assert_eq!((h.underflow, h.overflow), (1, 1));
        assert_eq!((h.counts[0], h.counts[2], h.counts[64]), (1, 2047, 1));
        samples[2037] = f64::NAN;
        samples[2049] = f64::INFINITY;
        assert_eq!(
            histogram(&samples, &edges),
            Err(Error::NonFiniteSample { index: 2037 })
        );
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
