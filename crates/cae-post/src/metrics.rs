//! 已对齐标量的等权误差统计。两列和误差使用相同单位。
//!
//! ```
//! use cae_post::metrics::compare;
//!
//! let report = compare(&[2., 4., 6.], &[1., 6., 4.])?;
//! assert_eq!(report.max_abs, 2.);
//! assert_eq!(report.max_index, 1);
//! assert_eq!(report.rmse, 3_f64.sqrt());
//! # Ok::<(), cae_post::metrics::Error>(())
//! ```

use crate::sum::Sum;
use std::fmt;

/// 配对误差。所有行等权，包括误差恰为零的行。结果满足 MAE ≤ RMSE ≤ 最大绝对误差。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// 平均绝对误差。
    pub mae: f64,
    /// 均方根误差，分母为样本数。
    pub rmse: f64,
    /// 最大绝对误差。
    pub max_abs: f64,
    /// 首次达到最大绝对误差的零基行号。
    pub max_index: usize,
}

/// 配对或求差失败。行号从零开始。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 两列长度不同。
    LengthMismatch { reference: usize, candidate: usize },
    /// 两列均为空。
    Empty,
    /// 参考值非有限。
    NonFiniteReference { index: usize },
    /// 待比较值非有限。
    NonFiniteCandidate { index: usize },
    /// 两个有限值相减溢出。
    DifferenceOverflow { index: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LengthMismatch {
                reference,
                candidate,
            } => write!(f, "expected {reference} candidate values, got {candidate}"),
            Self::Empty => f.write_str("no paired samples"),
            Self::NonFiniteReference { index } => write!(f, "non-finite reference at row {index}"),
            Self::NonFiniteCandidate { index } => write!(f, "non-finite candidate at row {index}"),
            Self::DifferenceOverflow { index } => write!(f, "difference overflow at row {index}"),
        }
    }
}

impl std::error::Error for Error {}

/// 逐行比较两个等长的非空切片，不跳过缺失或非法数据。无堆分配。
///
/// # Errors
/// 先检查长度，再按行检查参考值、待比较值和差值。返回首个错误。
pub fn compare(reference: &[f64], candidate: &[f64]) -> Result<Metrics, Error> {
    if reference.len() != candidate.len() {
        return Err(Error::LengthMismatch {
            reference: reference.len(),
            candidate: candidate.len(),
        });
    }
    if reference.is_empty() {
        return Err(Error::Empty);
    }
    let (max_abs, max_index) = peak(reference, candidate)?;
    if max_abs == 0. || reference.len() == 1 {
        return Ok(Metrics {
            mae: max_abs,
            rmse: max_abs,
            max_abs,
            max_index,
        });
    }
    // 取峰值所在的二次幂作尺度，次正规数统一用最小正规数。
    // 缩放后每项小于 2，最大非零项至少为 2⁻⁵²，平方不会全部下溢。
    let scale = f64::from_bits(max_abs.to_bits() & f64::INFINITY.to_bits()).max(f64::MIN_POSITIVE);
    let inverse = scale.recip();
    let mut absolute = Sum::default();
    let mut squares = Sum::default();
    for difference in differences(reference, candidate) {
        let d = difference * inverse;
        absolute.add_normalized(d);
        squares.add_normalized(d * d);
    }
    let n = reference.len() as f64;
    // 近常量样本的两项独立舍入时可能逆序，按均值不等式约束结果。
    let mae = (absolute.value() / n * scale).min(max_abs);
    let rmse = ((squares.value() / n).sqrt() * scale).clamp(mae, max_abs);
    Ok(Metrics {
        mae,
        rmse,
        max_abs,
        max_index,
    })
}

fn differences<'a>(a: &'a [f64], b: &'a [f64]) -> impl Iterator<Item = f64> + 'a {
    a.iter().zip(b).map(|(&x, &y)| (y - x).abs())
}

// 只在候选块内按原顺序定位，避免在整列归约中逐行维护下标。
fn peak(reference: &[f64], candidate: &[f64]) -> Result<(f64, usize), Error> {
    const BLOCK: usize = 256;
    let mut largest = 0;
    let mut start = 0;
    for (block, (a, b)) in reference
        .chunks(BLOCK)
        .zip(candidate.chunks(BLOCK))
        .enumerate()
    {
        // 绝对差的位模式按数值递增，非有限值大于所有有限值。
        let bits = differences(a, b).map(f64::to_bits).fold(0, u64::max);
        if bits > largest {
            largest = bits;
            start = block * BLOCK;
            if !f64::from_bits(bits).is_finite() {
                break;
            }
        }
    }
    // 非有限值的位序不能代表出错顺序，遇到首个异常块后按行回查。
    let value = f64::from_bits(largest);
    for (offset, d) in differences(&reference[start..], &candidate[start..])
        .take(BLOCK)
        .enumerate()
    {
        let index = start + offset;
        if !d.is_finite() {
            return Err(if !reference[index].is_finite() {
                Error::NonFiniteReference { index }
            } else if !candidate[index].is_finite() {
                Error::NonFiniteCandidate { index }
            } else {
                Error::DifferenceOverflow { index }
            });
        }
        if d == value {
            return Ok((value, index));
        }
    }
    unreachable!("非空候选块必含峰值或非有限差值")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_rows_count_and_first_peak_wins() -> Result<(), Error> {
        let a = [10., -2., 0., 7.];
        let b = [10., -6., 4., 7.];
        let result = compare(&a, &b)?;
        assert_eq!(
            result,
            Metrics {
                mae: 2.,
                rmse: 8_f64.sqrt(),
                max_abs: 4.,
                max_index: 1
            }
        );
        assert_eq!(compare(&b, &a)?, result);
        assert_eq!(
            compare(&[-0., 1.], &[0., 1.])?,
            Metrics {
                mae: 0.,
                rmse: 0.,
                max_abs: 0.,
                max_index: 0
            }
        );
        assert_eq!(
            compare(&[2.], &[-1.])?,
            Metrics {
                mae: 3.,
                rmse: 3.,
                max_abs: 3.,
                max_index: 0
            }
        );
        Ok(())
    }

    #[test]
    fn validates_lengths_then_first_failed_pair() {
        assert_eq!(compare(&[], &[]), Err(Error::Empty));
        assert_eq!(
            compare(&[f64::NAN], &[]),
            Err(Error::LengthMismatch {
                reference: 1,
                candidate: 0
            })
        );
        assert_eq!(
            compare(&[0., f64::NAN], &[0., f64::INFINITY]),
            Err(Error::NonFiniteReference { index: 1 })
        );
        assert_eq!(
            compare(&[1., f64::NAN], &[f64::NEG_INFINITY, 0.]),
            Err(Error::NonFiniteCandidate { index: 0 })
        );
        assert_eq!(
            compare(&[0., f64::MAX], &[0., -f64::MAX]),
            Err(Error::DifferenceOverflow { index: 1 })
        );
    }

    #[test]
    fn first_peak_survives_block_boundaries_and_partial_tail() -> Result<(), Error> {
        let a = [0.; 515];
        let mut b = a;
        b[255] = -3.;
        b[256] = 3.;
        b[514] = -3.;
        assert_eq!(compare(&a, &b)?.max_index, 255);
        b[514] = 4.;
        let m = compare(&a, &b)?;
        assert_eq!((m.max_abs, m.max_index), (4., 514));
        assert_eq!(m.mae, 10. / 515.);
        assert_eq!(m.rmse, (34_f64 / 515.).sqrt());
        Ok(())
    }

    #[test]
    fn first_error_precedes_larger_nan_payload() {
        let mut a = [0.; 520];
        let mut b = a;
        b[255] = f64::MAX;
        b[260] = f64::INFINITY;
        a[261] = f64::from_bits(u64::MAX);
        b[519] = f64::NAN;
        assert_eq!(
            compare(&a, &b),
            Err(Error::NonFiniteCandidate { index: 260 })
        );
        a[260] = -f64::MAX;
        b[260] = f64::MAX;
        assert_eq!(
            compare(&a, &b),
            Err(Error::DifferenceOverflow { index: 260 })
        );
    }

    #[test]
    fn scale_before_squaring() -> Result<(), Error> {
        for d in [
            f64::from_bits(1),
            f64::MIN_POSITIVE,
            1e-250,
            1e250,
            f64::MAX,
        ] {
            let same = compare(&[0.; 2], &[d, -d])?;
            assert_eq!(same.mae, d);
            assert_eq!(same.rmse, d);
            assert_eq!(same.max_index, 0);
            let sparse = compare(&[0.; 4], &[0., 0., d, 0.])?;
            assert_eq!(sparse.mae, d / 4.);
            assert_eq!(sparse.rmse, d / 2.);
            assert_eq!(sparse.max_index, 2);
        }
        Ok(())
    }

    #[test]
    fn near_constant_errors_obey_mean_bounds() -> Result<(), Error> {
        let e = f64::EPSILON;
        let m = compare(&[0.; 3], &[1. + 7. * e, 1. + 4. * e, 1. + 3. * e])?;
        assert_eq!(m.mae, 1. + 5. * e);
        assert!(m.mae <= m.rmse && m.rmse <= m.max_abs);
        Ok(())
    }

    #[test]
    fn compensation_keeps_small_contributions() -> Result<(), Error> {
        // 1 后每次加 2⁻⁵⁴ 都会被舍去，七项合计超过一个 ULP。
        let mut errors = [f64::EPSILON / 4.; 8];
        errors[0] = 1.;
        assert_eq!(
            compare(&[0.; 8], &errors)?.mae,
            (1. + 2. * f64::EPSILON) / 8.
        );
        errors[1..].fill(2_f64.powi(-27));
        assert_eq!(
            compare(&[0.; 8], &errors)?.rmse,
            ((1. + 2. * f64::EPSILON) / 8.).sqrt()
        );
        Ok(())
    }
}
