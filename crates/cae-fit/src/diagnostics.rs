//! 含截距的等权线性回归诊断。行序对应原始样本，参数数目包含截距。
//!
//! ```
//! use cae_fit::diagnostics::{cross_validate, scores};
//!
//! let x = [1., 0., 1., 1., 1., 2., 1., 3.];
//! let y = [1., 3., 5., 7.];
//! let held = cross_validate(&x, 2, &y, &[0, 1, 0, 1], 1e-12)?;
//! let report = scores(&y, &y, 2, Some(&held))?;
//! assert_eq!(report.predicted, Some(1.));
//! # Ok::<(), cae_fit::diagnostics::Error>(())
//! ```

use crate::{CompensatedSum, Error as FitError, LeastSquares, compensated_sum, reserve};
use std::{
    fmt,
    num::NonZeroUsize,
    sync::atomic::{AtomicUsize, Ordering},
};

/// 诊断失败。行列下标从零开始，折标识保留调用方原值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 输入形状、观测值、设计矩阵、阈值、容量或数值范围错误。
    Fit(FitError),
    /// 样本内或留出预测含非有限值。
    NonFinitePrediction { index: usize },
    /// 同一重复组内拟合值不一致。
    InconsistentFit { index: usize },
    /// 指定折的训练或预测失败。
    Fold { id: usize, source: FitError },
}

impl From<FitError> for Error {
    fn from(value: FitError) -> Self {
        Self::Fit(value)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fit(error) => error.fmt(f),
            Self::NonFinitePrediction { index } => write!(f, "nonfinite prediction at row {index}"),
            Self::InconsistentFit { index } => {
                write!(f, "inconsistent fitted value at row {index}")
            }
            Self::Fold { id, source } => write!(f, "fold {id}: {source}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Fit(e) | Self::Fold { source: e, .. } => Some(e),
            _ => None,
        }
    }
}

/// 决定系数。常量响应的总离差为零，三项均为 None。保留负值。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scores {
    /// 1 − 残差平方和 / 总离差平方和。
    pub r_squared: Option<f64>,
    /// 按残差和总离差自由度调整。残差自由度为零时为 None。
    pub adjusted: Option<f64>,
    /// 用逐行留出误差平方和代替残差平方和。未提供留出预测时为 None。
    pub predicted: Option<f64>,
}

// 绝对值高 32 位包含完整指数，高位取最大值既能检出无穷与 NaN，也能
// 确定缩放所需的二次幂。用 u32 归约，避免逐项分支。
fn peak_exponent(values: &[f64]) -> f64 {
    let high = values
        .iter()
        .map(|x| (x.abs().to_bits() >> 32) as u32)
        .max()
        .unwrap_or(0);
    f64::from_bits((u64::from(high) << 32) & f64::INFINITY.to_bits())
}

fn validate(y: &[f64], fitted: &[f64], p: usize) -> Result<f64, Error> {
    if y.len() != fitted.len() || p == 0 || p > y.len() {
        return Err(FitError::InvalidShape.into());
    }
    let peak = peak_exponent(y);
    // 非有限输入按原行序重查，同行先报告观测值错误。
    if !peak.is_finite() || !peak_exponent(fitted).is_finite() {
        for (index, (&a, &b)) in y.iter().zip(fitted).enumerate() {
            if !a.is_finite() {
                return Err(FitError::NonFiniteResponse { index }.into());
            }
            if !b.is_finite() {
                return Err(Error::NonFinitePrediction { index });
            }
        }
    }
    Ok(peak)
}

/// 计算决定系数。拟合值、可选留出预测须与观测行序一致。调整项假定模型含截距且满秩。
/// 预测项以全部观测相对总均值的离差平方和为分母。
///
/// # Errors
/// 拒绝非有限输入、列长不一致、参数数目不在 1 到样本数之间和数值越界。
pub fn scores(
    observed: &[f64],
    fitted: &[f64],
    parameters: usize,
    held_out: Option<&[f64]>,
) -> Result<Scores, Error> {
    let peak = validate(observed, fitted, parameters)?;
    if let Some(held) = held_out {
        if held.len() != observed.len() {
            return Err(FitError::InvalidShape.into());
        }
        if !peak_exponent(held).is_finite()
            && let Some(index) = held.iter().position(|x| !x.is_finite())
        {
            return Err(Error::NonFinitePrediction { index });
        }
    }
    let missing = Scores {
        r_squared: None,
        adjusted: None,
        predicted: None,
    };
    if observed.iter().all(|&v| v == observed[0]) {
        return Ok(missing);
    }
    let n = observed.len();
    // 以二的幂共同缩放，先减去首行再求中心，保留大偏移下的微小离差。
    let scale = peak.max(f64::MIN_POSITIVE).recip();
    let origin = observed[0] * scale;
    let mean = compensated_sum(observed.iter().map(|x| x * scale - origin)) / n as f64;
    let total = compensated_sum(observed.iter().map(|x| {
        let d = x * scale - origin - mean;
        d * d
    }));
    if total == 0. {
        return Ok(missing);
    }
    let ratio = |pred: &[f64]| -> Result<f64, Error> {
        let errors = observed
            .iter()
            .zip(pred)
            .map(|(x, y)| x * scale - y * scale);
        let mut r = compensated_sum(errors.clone().map(|d| d * d)) / total;
        if !r.is_finite() {
            // 平方或累加可能先于比值溢出。先除以总离差的二范数，再计算平方和。
            let norm = total.sqrt();
            r = compensated_sum(errors.map(|d| {
                let x = d / norm;
                x * x
            }));
        }
        if !r.is_finite() {
            return Err(FitError::NumericRange.into());
        }
        Ok(r)
    };
    let residual = ratio(fitted)?;
    let adjusted =
        (n > parameters).then(|| 1. - residual * ((n - 1) as f64 / (n - parameters) as f64));
    if adjusted.is_some_and(|x| !x.is_finite()) {
        return Err(FitError::NumericRange.into());
    }
    Ok(Scores {
        r_squared: Some(1. - residual),
        adjusted,
        predicted: held_out.map(ratio).transpose()?.map(|r| 1. - r),
    })
}

// 先按标识升序分组，组内保留原行序。
fn group_order(groups: &[usize]) -> Result<Vec<usize>, Error> {
    if groups.is_sorted() {
        let mut order = reserve(groups.len())?;
        order.extend(0..groups.len());
        return Ok(order);
    }
    unsorted_order(groups)
}

fn unsorted_order(groups: &[usize]) -> Result<Vec<usize>, Error> {
    let mut order = reserve(groups.len())?;
    let (min, max) = groups
        .iter()
        .fold((usize::MAX, 0), |(lo, hi), &g| (lo.min(g), hi.max(g)));
    let span = max - min;
    // 乱序输入至少两行。稀疏标识只取高位，使桶数不超过行数。
    let shift = if span < groups.len() {
        0
    } else {
        span.ilog2() + 1 - groups.len().ilog2()
    };
    let size = (span >> shift) + 1;
    let bucket = |g: usize| (g - min) >> shift;
    // 稀疏小表直接排序。大表先检查前 16 行，若不同标识已挤入同一桶，
    // 直接排序以免为集中分布重复工作。未探测到的冲突仍会在散射后处理。
    let scatter = shift == 0
        || (groups.len() >= 64 && {
            let mut probe = std::array::from_fn::<_, 16, _>(|i| groups[i]);
            probe.sort_unstable();
            probe
                .windows(2)
                .all(|w| w[0] == w[1] || bucket(w[0]) != bucket(w[1]))
        });
    let key = |&i: &usize| (groups[i], i);
    if scatter && let Ok(mut next) = reserve::<usize>(size) {
        next.resize(size, 0);
        for &g in groups {
            next[bucket(g)] += 1;
        }
        let mut start = 0;
        for slot in &mut next {
            let count = *slot;
            *slot = start;
            start += count;
        }
        order.resize(groups.len(), 0);
        for (i, &g) in groups.iter().enumerate() {
            order[next[bucket(g)]] = i;
            next[bucket(g)] += 1;
        }
        // 稳定散射后每个起点已推进至桶尾，只需重排桶内发生逆序的部分。
        if shift > 0 && !order.is_sorted_by_key(|&i| groups[i]) {
            let mut start = 0;
            for end in next {
                let range = &mut order[start..end];
                if !range.is_sorted_by_key(|&i| groups[i]) {
                    range.sort_unstable_by_key(key);
                }
                start = end;
            }
        }
    } else {
        order.extend(0..groups.len());
        order.sort_unstable_by_key(key);
    }
    Ok(order)
}

/// 用任意整数标识折，逐折排除同一标识的所有行，返回原行序的留出预测。
/// 输入设计矩阵按行排列。折内模型用 [LeastSquares::new] 的相对秩阈值。
///
/// # Errors
/// 各列须等长非空，至少两折。任一训练集欠定、秩不足、数值越界时返回该折错误，
/// 不返回部分预测。非有限样本按原始行列报告。
pub fn cross_validate(
    design: &[f64],
    columns: usize,
    observed: &[f64],
    folds: &[usize],
    relative_tolerance: f64,
) -> Result<Vec<f64>, Error> {
    cross_validate_with_threads(
        design,
        columns,
        observed,
        folds,
        relative_tolerance,
        NonZeroUsize::MIN,
    )
}

/// 与 [cross_validate] 相同，线程预算包含调用线程。按折数、工作量和额外缓冲区限制并行度。
/// 每组独立分配训练矩阵与分解空间。线程启动失败时由调用线程接管未分配的折。
///
/// # Errors
/// 输入及失败条件同 [cross_validate]。多折失败时报告标识最小的失败折。
pub fn cross_validate_with_threads(
    design: &[f64],
    columns: usize,
    observed: &[f64],
    folds: &[usize],
    relative_tolerance: f64,
    threads: NonZeroUsize,
) -> Result<Vec<f64>, Error> {
    let n = observed.len();
    if columns == 0
        || n == 0
        || observed.len() != folds.len()
        || n.checked_mul(columns) != Some(design.len())
    {
        return Err(FitError::InvalidShape.into());
    }
    if !(0. < relative_tolerance && relative_tolerance < 1.) {
        return Err(FitError::InvalidTolerance.into());
    }
    if let Some(i) = design.iter().position(|x| !x.is_finite()) {
        return Err(FitError::NonFiniteDesign {
            row: i / columns,
            column: i % columns,
        }
        .into());
    }
    if let Some(index) = observed.iter().position(|x| !x.is_finite()) {
        return Err(FitError::NonFiniteResponse { index }.into());
    }
    let order = group_order(folds)?;
    if folds[order[0]] == folds[order[n - 1]] {
        return Err(FitError::InvalidShape.into());
    }
    if threads.get() == 1 {
        return predict_folds(
            design,
            observed,
            folds,
            relative_tolerance,
            &order,
            0..n,
            None,
        );
    }
    schedule_folds(
        design,
        observed,
        folds,
        relative_tolerance,
        &order,
        |count| fold_threads(n, columns, count, threads.get()),
    )
}

fn schedule_folds(
    design: &[f64],
    observed: &[f64],
    folds: &[usize],
    relative_tolerance: f64,
    order: &[usize],
    workers_for: impl FnOnce(usize) -> usize,
) -> Result<Vec<f64>, Error> {
    let n = observed.len();
    let predict = |range, stop| {
        predict_folds(
            design,
            observed,
            folds,
            relative_tolerance,
            order,
            range,
            stop,
        )
    };
    let groups = order.chunk_by(|&i, &j| folds[i] == folds[j]);
    let count = groups.clone().count();
    let workers = workers_for(count);
    if workers == 1 {
        return predict(0..n, None);
    }
    // 只取消失败组之后的任务。更早的组仍须完成，才能确定最小失败折号。
    let stop = AtomicUsize::new(n);
    let predict = |range: std::ops::Range<usize>| {
        let start = range.start;
        predict(range, Some(&stop)).inspect_err(|_| {
            stop.fetch_min(start, Ordering::Relaxed);
        })
    };
    std::thread::scope(|scope| {
        let mut jobs = Vec::with_capacity(workers - 1);
        let mut tail = groups.rev();
        let mut end = n;
        // 从尾部按整折分配，启动失败时未分配部分仍是连续前缀。
        for i in (1..workers).rev() {
            let size = count / workers + usize::from(i < count % workers);
            let len = tail.by_ref().take(size).map(<[usize]>::len).sum::<usize>();
            let start = end - len;
            let Ok(job) =
                std::thread::Builder::new().spawn_scoped(scope, move || predict(start..end))
            else {
                break;
            };
            jobs.push((start..end, job));
            end = start;
        }
        let mut predictions = predict(0..end)?;
        for (range, job) in jobs.into_iter().rev() {
            let part = job
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
            for &i in &order[range] {
                predictions[i] = part[i];
            }
        }
        Ok(predictions)
    })
}

// 估算每个额外工作组的训练矩阵、Q、响应、预测、压缩 R、系数和置换表。
// 最多为这些数组额外预留 32 MiB，不含线程栈。输入形状已验证。
fn fold_threads(rows: usize, columns: usize, count: usize, budget: usize) -> usize {
    if budget == 1 || columns >= rows {
        return 1;
    }
    let entries = rows * columns;
    // 每增加一个工作组都要独立复制训练数据并启动线程。
    let work = entries.saturating_mul(columns).saturating_mul(count - 1);
    let triangle = columns.saturating_mul(columns + 1) / 2;
    let bytes = (entries + rows + columns)
        .saturating_mul(2)
        .saturating_add(triangle)
        .saturating_mul(size_of::<f64>());
    budget
        .min(count)
        .min(1 + work / 65_536)
        .min(1 + (32 << 20) / bytes)
        .max(1)
}

fn predict_folds(
    design: &[f64],
    observed: &[f64],
    folds: &[usize],
    relative_tolerance: f64,
    order: &[usize],
    range: std::ops::Range<usize>,
    stop: Option<&AtomicUsize>,
) -> Result<Vec<f64>, Error> {
    let n = observed.len();
    let columns = design.len() / n;
    let mut training = reserve(design.len())?;
    let mut response = reserve(n)?;
    let mut predictions = reserve(n)?;
    predictions.resize(n, 0.);
    let mut beta = Vec::new();
    let mut previous = None;
    let row = |i: usize| &design[i * columns..][..columns];
    // 只重排一次，让每一折占据连续区间，后续复用同一组缓冲区。
    for &i in order {
        training.extend_from_slice(row(i));
        response.push(observed[i]);
    }
    let mut start = range.start;
    for group in order[range].chunk_by(|&i, &j| folds[i] == folds[j]) {
        // 只有已确定前组错误才会触发，部分预测由作用域回收。
        if stop.is_some_and(|limit| start >= limit.load(Ordering::Relaxed)) {
            break;
        }
        let id = folds[group[0]];
        let fail = |source| Error::Fold { id, source };
        let end = start + group.len();
        // 把尾部样本暂存到留出位置，训练后再还原，不移动整段后缀。
        let keep = n - group.len();
        let moved = group.len().min(n - end);
        training.copy_within((n - moved) * columns.., start * columns);
        response.copy_within(n - moved.., start);
        let model = LeastSquares::factor(
            &training[..keep * columns],
            columns,
            relative_tolerance,
            previous,
        )
        .map_err(fail)?;
        model
            .solve_into(&response[..keep], &mut beta)
            .map_err(fail)?;
        previous = Some(model);
        for (offset, &i) in group.iter().enumerate() {
            let mut value = CompensatedSum::default();
            for (&x, &b) in row(i).iter().zip(&beta) {
                let term = x * b;
                if x != 0. && b != 0. && !term.is_normal() {
                    return Err(fail(FitError::NumericRange));
                }
                value.add(term);
            }
            let y = value.total();
            if !y.is_finite() {
                return Err(fail(FitError::NumericRange));
            }
            predictions[i] = y;
            if offset < moved {
                let j = start + offset;
                training[j * columns..][..columns].copy_from_slice(row(i));
                response[j] = observed[i];
            }
        }
        start = end;
    }
    Ok(predictions)
}

/// 等权重复试验的残差分解。平方和单位为响应单位的平方。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LackOfFit {
    /// 组内离差平方和。
    pub pure_error_ss: f64,
    /// 样本数减去不同设计点数。
    pub pure_error_df: usize,
    /// 各设计点均值与拟合值之差的平方按组大小加权之和。
    pub lack_of_fit_ss: f64,
    /// 不同设计点数减去参数数目。
    pub lack_of_fit_df: usize,
    /// 失拟均方除以纯误差均方。缺少自由度或纯误差为零时为 None。
    pub f_statistic: Option<f64>,
}

/// 分解满秩最小二乘模型的残差。相同设计点的重复观测须有同一组标识和相同拟合值。
/// F 检验解释要求独立、等方差的正态误差。分组及模型秩由调用方确认。
///
/// # Errors
/// 拒绝列长不符、非有限值、组内拟合值不一致、参数数目超过组数或数值越界。
/// 非零离差的平方须为正规数。输入尺度过小时可先统一变换响应单位。
pub fn lack_of_fit(
    observed: &[f64],
    fitted: &[f64],
    groups: &[usize],
    parameters: usize,
) -> Result<LackOfFit, Error> {
    validate(observed, fitted, parameters)?;
    if groups.len() != observed.len() {
        return Err(FitError::InvalidShape.into());
    }
    // 已分组的连续行直接访问，省去行号分配和间接索引。
    if groups.is_sorted() {
        grouped_fit(observed, fitted, groups, parameters, |i| i)
    } else {
        let order = unsorted_order(groups)?;
        grouped_fit(observed, fitted, groups, parameters, |i| order[i])
    }
}

fn grouped_fit(
    observed: &[f64],
    fitted: &[f64],
    groups: &[usize],
    parameters: usize,
    row: impl Fn(usize) -> usize,
) -> Result<LackOfFit, Error> {
    let mut count = 0;
    let mut pure = CompensatedSum::default();
    let mut lack = CompensatedSum::default();
    let mut start = 0;
    while start < groups.len() {
        count += 1;
        let first = row(start);
        // 首行相对自身的离差为零，寻找组尾时一并累计后续各行的离差。
        let origin = observed[first];
        let mut total = CompensatedSum::default();
        let mut end = start + 1;
        while end < groups.len() && groups[row(end)] == groups[first] {
            total.add(observed[row(end)] - origin);
            end += 1;
        }
        let n = (end - start) as f64;
        let mean = total.total() / n;
        // 直接计算组均值残差，避免用两个接近的平方和相减。
        let mut residual = CompensatedSum::default();
        for i in (start..end).map(&row) {
            if fitted[i] != fitted[first] {
                return Err(Error::InconsistentFit { index: i });
            }
            residual.add(observed[i]);
            residual.add(-fitted[i]);
            pure.add(square(observed[i] - origin - mean)?);
        }
        lack.add(square(residual.total() / n.sqrt())?);
        start = end;
    }
    let pure_error_ss = pure.total();
    let lack_of_fit_ss = lack.total();
    if !pure_error_ss.is_finite() || !lack_of_fit_ss.is_finite() {
        return Err(FitError::NumericRange.into());
    }
    let pure_error_df = groups.len() - count;
    let lack_of_fit_df = count
        .checked_sub(parameters)
        .ok_or(FitError::InvalidShape)?;
    let f_statistic = if pure_error_df == 0 || lack_of_fit_df == 0 || pure_error_ss == 0. {
        None
    } else {
        let f = (lack_of_fit_ss / lack_of_fit_df as f64) / (pure_error_ss / pure_error_df as f64);
        if !f.is_finite() || (lack_of_fit_ss != 0. && f == 0.) {
            return Err(FitError::NumericRange.into());
        }
        Some(f)
    };
    Ok(LackOfFit {
        pure_error_ss,
        pure_error_df,
        lack_of_fit_ss,
        lack_of_fit_df,
        f_statistic,
    })
}

fn square(x: f64) -> Result<f64, Error> {
    let sq = x * x;
    if x != 0. && !sq.is_normal() {
        Err(FitError::NumericRange.into())
    } else {
        Ok(sq)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratios_preserve_scale_and_negative_values() -> Result<(), Error> {
        // 总离差平方和为 2s²，残差平方和为 s²，预测误差平方和为 8s²。
        for s in [1., f64::MAX, f64::from_bits(1)] {
            let y = [-s, 0., s];
            let r = scores(&y, &[-s, 0., 0.], 2, Some(&[s, 0., -s]))?;
            assert_eq!(r.r_squared, Some(0.5));
            assert_eq!(r.adjusted, Some(0.));
            assert_eq!(r.predicted, Some(-3.));
        }
        let y = [1., 1. + f64::EPSILON];
        let r = scores(&y, &[1.; 2], 2, None)?;
        assert_eq!(r.r_squared, Some(-1.));
        assert_eq!(r.adjusted, None);
        assert_eq!(r.predicted, None);
        assert_eq!(scores(&[3.; 2], &[0.; 2], 1, None)?.r_squared, None);
        Ok(())
    }

    #[test]
    fn finite_ratios_survive_overflowing_residual_sums() -> Result<(), Error> {
        let y = [-1., 1., -1., 1.];
        let report = scores(&y, &[0.; 4], 1, Some(&[1e154; 4]))?;
        assert_eq!(report.r_squared, Some(0.));
        assert_eq!(report.predicted, Some(-1e308));
        // 单项平方也会溢出，但四个样本的总离差平方和为 4。
        let report = scores(&y, &[2e154, 1., -1., 1.], 1, None)?;
        assert_eq!(report.r_squared, Some(-1e308));
        assert_eq!(report.adjusted, report.r_squared);
        assert_eq!(
            scores(&y, &[0.; 4], 1, Some(&[2e154; 4])),
            Err(Error::Fit(FitError::NumericRange))
        );
        Ok(())
    }

    #[test]
    fn validation_keeps_first_error_and_detects_low_nan_payload() {
        let nan = f64::from_bits(f64::NEG_INFINITY.to_bits() | 1);
        let mut y = [-0.; 17];
        let mut fitted = [f64::MAX; 17];
        fitted[3] = nan;
        y[15] = f64::INFINITY;
        assert_eq!(
            scores(&y, &fitted, 1, None),
            Err(Error::NonFinitePrediction { index: 3 })
        );
        y[3] = nan;
        assert_eq!(
            scores(&y, &fitted, 1, None),
            Err(Error::Fit(FitError::NonFiniteResponse { index: 3 }))
        );
        assert_eq!(
            scores(&[0., -0.], &[1., 1.], 1, Some(&[0., nan])),
            Err(Error::NonFinitePrediction { index: 1 })
        );
    }

    #[test]
    fn scores_validate_before_constant_shortcut() {
        assert_eq!(
            scores(&[], &[], 0, None),
            Err(Error::Fit(FitError::InvalidShape))
        );
        assert_eq!(
            scores(&[1.], &[1.], 1, Some(&[])),
            Err(Error::Fit(FitError::InvalidShape))
        );
        assert_eq!(
            scores(&[1.], &[1.], 1, Some(&[f64::NAN])),
            Err(Error::NonFinitePrediction { index: 0 })
        );
        assert_eq!(
            scores(&[1.], &[f64::NAN], 1, None),
            Err(Error::NonFinitePrediction { index: 0 })
        );
        assert_eq!(
            scores(&[f64::INFINITY], &[0.], 1, None),
            Err(Error::Fit(FitError::NonFiniteResponse { index: 0 }))
        );
        assert_eq!(
            scores(&[1e-300, 0.], &[f64::MAX; 2], 1, None),
            Err(Error::Fit(FitError::NumericRange))
        );
    }

    #[test]
    fn fold_budget_respects_work_groups_and_scratch_space() {
        assert_eq!(fold_threads(512, 4, 9, 1), 1);
        assert_eq!(fold_threads(512, 4, 9, 8), 2);
        assert_eq!(fold_threads(1024, 4, 8, 4), 2);
        assert_eq!(fold_threads(512, 4, 17, 8), 3);
        assert_eq!(fold_threads(2048, 8, 8, 5), 5);
        assert_eq!(fold_threads(2048, 8, 8, usize::MAX), 8);
        assert_eq!(fold_threads(100_000, 8, 8, 8), 3);
        assert_eq!(fold_threads(300_000, 8, 8, 8), 1);
    }

    #[test]
    fn stopped_group_skips_rank_deficient_training() -> Result<(), Error> {
        let stop = AtomicUsize::new(0);
        let groups = [0, 1];
        // 后组若仍执行分解，全零设计矩阵会报秩亏。
        let discarded = predict_folds(
            &[0.; 2],
            &[1.; 2],
            &groups,
            1e-12,
            &groups,
            1..2,
            Some(&stop),
        )?;
        assert_eq!(discarded, [0.; 2]);
        Ok(())
    }

    #[test]
    fn parallel_folds_preserve_predictions_and_first_error() -> Result<(), Error> {
        // 十七折大小不等，分成 6、6、5 三组。标识顺序与输入行序相反。
        let small = cfg!(miri) && option_env!("YUKI_MIRI_SMALL") == Some("1");
        let rows = if small { 32 } else { 512 };
        let folds: Vec<_> = (0..rows).map(|i| usize::MAX - i % 17).collect();
        let y: Vec<_> = (0..rows).map(|i| (i % 17) as f64).collect();
        let mut design: Vec<_> = (0..rows)
            .flat_map(|i| [1., (i % 2) as f64, (i % 3) as f64, (i % 5) as f64])
            .collect();
        let predict = |x: &[f64]| {
            if small {
                // 小矩阵达不到并行阈值，沿用完整夹具的工作组数。
                schedule_folds(x, &y, &folds, 1e-12, &group_order(&folds)?, |_| 3)
            } else {
                cross_validate_with_threads(x, 4, &y, &folds, 1e-12, NonZeroUsize::MAX)
            }
        };
        let serial = cross_validate(&design, 4, &y, &folds, 1e-12)?;
        for (left, right) in predict(&design)?.iter().zip(serial) {
            assert_eq!(left.to_bits(), right.to_bits());
        }
        // 仅中间组的一折持有第四列的非零值，留出这折时才秩亏。
        for (row, &fold) in design.as_chunks_mut::<4>().0.iter_mut().zip(&folds) {
            row[3] = f64::from(fold == usize::MAX - 8);
        }
        assert_eq!(
            predict(&design),
            Err(Error::Fold {
                id: usize::MAX - 8,
                source: FitError::RankDeficient { rank: 3 },
            })
        );
        design.fill(1.);
        assert_eq!(
            predict(&design),
            Err(Error::Fold {
                id: usize::MAX - 16,
                source: FitError::RankDeficient { rank: 1 },
            })
        );
        Ok(())
    }

    #[test]
    fn unequal_folds_preserve_order_and_exclude_all_peers() -> Result<(), Error> {
        let ids = [42, usize::MAX, 0, 42, 42, 0, 42];
        let y = [3., 11., 7., 5., 9., 13., -3.];
        let held = cross_validate(&[1.; 7], 1, &y, &ids, 1e-12)?;
        for (i, &prediction) in held.iter().enumerate() {
            let train = (0..y.len()).filter(|&k| ids[k] != ids[i]);
            let expected = train.clone().map(|k| y[k]).sum::<f64>() / train.count() as f64;
            // 常数列的 QR 与直接求均值允许约十次浮点运算的累计误差。
            assert!((prediction - expected).abs() < 1e-13);
        }
        Ok(())
    }

    #[test]
    fn varying_fold_sizes_rebuild_the_entire_factorization() -> Result<(), Error> {
        // 依次留出 3、1、2 行，训练矩阵先扩大再缩小。后两折改用第二列作为首主元。
        let folds = [0, 0, 0, 1, 2, 2];
        let design = [1., 6., 1., 7., 1., 8., 1., 0., 1., 0.25, 1., 0.5];
        let y = [13., 15., 17., 1., 1.5, 2.];
        let predictions = cross_validate(&design, 2, &y, &folds, 1e-12)?;
        for (value, expected) in predictions.iter().zip(y) {
            assert!((value - expected).abs() < 1e-12);
        }
        Ok(())
    }

    #[test]
    fn folds_reject_bad_input_and_report_rank_failure() {
        let fit = |x: &[f64], y: &[f64], g: &[usize]| cross_validate(x, 1, y, g, 1e-12);
        assert_eq!(
            fit(&[1.; 2], &[1.; 2], &[3; 2]),
            Err(Error::Fit(FitError::InvalidShape))
        );
        assert_eq!(
            fit(&[1.; 2], &[1.; 2], &[3]),
            Err(Error::Fit(FitError::InvalidShape))
        );
        assert_eq!(
            fit(&[1., f64::NAN], &[1.; 2], &[4, 3]),
            Err(Error::Fit(FitError::NonFiniteDesign { row: 1, column: 0 }))
        );
        assert_eq!(
            fit(&[1.; 2], &[f64::INFINITY, 1.], &[4, 3]),
            Err(Error::Fit(FitError::NonFiniteResponse { index: 0 }))
        );
        assert_eq!(
            fit(&[0., 1.], &[1.; 2], &[42, 3]),
            Err(Error::Fold {
                id: 3,
                source: FitError::RankDeficient { rank: 0 }
            })
        );
        assert_eq!(
            cross_validate(&[1., 1., 1., 2.], 2, &[1.; 2], &[2, 1], 1e-12),
            Err(Error::Fold {
                id: 1,
                source: FitError::InvalidShape
            })
        );
        assert_eq!(
            cross_validate(&[1.; 2], 1, &[1.; 2], &[2, 1], 0.),
            Err(Error::Fit(FitError::InvalidTolerance))
        );
    }

    #[test]
    fn sorted_replicates_match_interleaved_rows() -> Result<(), Error> {
        let sorted = lack_of_fit(
            &[1., 3., 6., 8., 10.],
            &[2., 2., 5., 9., 9.],
            &[0, 0, 1, 2, 2],
            1,
        )?;
        let mixed = lack_of_fit(
            &[1., 8., 6., 3., 10.],
            &[2., 9., 5., 2., 9.],
            &[0, 2, 1, 0, 2],
            1,
        )?;
        assert_eq!(sorted, mixed);
        assert_eq!(
            lack_of_fit(
                &[1., 3., 6., 8., 10.],
                &[2., 2., 5., 9., 8.],
                &[0, 0, 1, 2, 2],
                1
            ),
            Err(Error::InconsistentFit { index: 4 })
        );
        Ok(())
    }

    #[test]
    fn replicated_constant_model_decomposes_residuals() -> Result<(), Error> {
        // 两组均值 1、5，整体均值 3，纯误差和为 4，失拟和为 16。
        let report = lack_of_fit(&[0., 4., 2., 6.], &[3.; 4], &[8, 1, 8, 1], 1)?;
        assert_eq!(report.pure_error_ss, 4.);
        assert_eq!((report.pure_error_df, report.lack_of_fit_df), (2, 1));
        // 组大小开方后再平方有一次舍入。
        assert!((report.lack_of_fit_ss - 16.).abs() < 1e-14);
        assert!((report.f_statistic.ok_or(FitError::InvalidShape)? - 8.).abs() < 1e-14);
        let report = lack_of_fit(&[1e100, -1e100], &[1.; 2], &[0; 2], 1)?;
        assert!((report.lack_of_fit_ss - 2.).abs() < 1e-14);
        assert_eq!(report.f_statistic, None);
        assert_eq!(
            lack_of_fit(&[1., 2.], &[1.5; 2], &[0, 1], 1)?.f_statistic,
            None
        );
        assert_eq!(
            lack_of_fit(&[1., 1., 2., 2.], &[1.5; 4], &[0, 0, 1, 1], 1)?.f_statistic,
            None
        );
        Ok(())
    }

    #[test]
    fn group_order_preserves_error_and_prediction_order() -> Result<(), Error> {
        let dense = [5, 2, 0, 5, 0, 2];
        let shifted = dense.map(|g| usize::MAX - (5 - g));
        let sparse = dense.map(|g| if g == 5 { usize::MAX } else { g });
        let y = [2., 3., 4., 1., 5., 6.];
        let predict = |groups: &[usize]| cross_validate(&[1.; 6], 1, &y, groups, 1e-12);
        assert_eq!(predict(&dense)?, predict(&sparse)?);
        assert_eq!(predict(&dense)?, predict(&shifted)?);
        for ids in [dense, shifted, sparse] {
            // 最小标识的第二行在另一组首个不一致行之后，仍按标识优先报告。
            assert_eq!(
                lack_of_fit(&y, &y, &ids, 1),
                Err(Error::InconsistentFit { index: 4 })
            );
        }
        Ok(())
    }

    #[test]
    fn sparse_buckets_keep_row_order_after_late_collisions() -> Result<(), Error> {
        let mut groups = std::array::from_fn::<_, 65, _>(|i| usize::MAX / 32 * (i % 32));
        groups[17] = 2;
        groups[18] = 1;
        groups[19] = 2;
        groups[20] = usize::MAX;
        groups[21] = usize::MAX - 1;
        for offset in [0, 8] {
            groups.rotate_left(offset);
            let mut expected: Vec<_> = (0..groups.len()).collect();
            expected.sort_by_key(|&i| groups[i]);
            assert_eq!(group_order(&groups)?, expected);
        }
        Ok(())
    }

    #[test]
    fn replicate_labels_and_ranges_are_checked() {
        assert_eq!(
            lack_of_fit(&[0., 1e-160], &[0.; 2], &[0; 2], 1),
            Err(Error::Fit(FitError::NumericRange))
        );
        assert_eq!(
            lack_of_fit(&[1.; 2], &[1., 2.], &[1, 1], 1),
            Err(Error::InconsistentFit { index: 1 })
        );
        assert_eq!(
            lack_of_fit(&[1.; 2], &[1.; 2], &[1, 1], 2),
            Err(Error::Fit(FitError::InvalidShape))
        );
        assert_eq!(
            lack_of_fit(&[1.; 2], &[1.; 2], &[1], 1),
            Err(Error::Fit(FitError::InvalidShape))
        );
        assert_eq!(
            lack_of_fit(&[f64::MAX, -f64::MAX], &[0.; 2], &[1, 1], 1),
            Err(Error::Fit(FitError::NumericRange))
        );
    }
}
