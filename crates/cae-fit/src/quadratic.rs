//! 完整二次响应面。拟合与求值使用相同的因素顺序、单位和编码。

use crate::{Error, reserve};

/// 返回完整二次基的项数，含常数项。
///
/// # Errors
/// 因素数为零时返回 [Error::InvalidShape]，项数超出索引范围时返回 [Error::Capacity]。
pub fn term_count(factors: usize) -> Result<usize, Error> {
    if factors == 0 {
        return Err(Error::InvalidShape);
    }
    // 相邻整数必有一个偶数，先除再乘以保留所有可表示的项数。
    let a = factors.checked_add(1).ok_or(Error::Capacity)?;
    let b = a.checked_add(1).ok_or(Error::Capacity)?;
    let (a, b) = if a.is_multiple_of(2) {
        (a / 2, b)
    } else {
        (a, b / 2)
    };
    a.checked_mul(b).ok_or(Error::Capacity)
}

#[inline]
fn validate(factors: &[f64]) -> Result<(), Error> {
    // 非零交叉项的绝对值介于对应的两个平方之间，统一检查平方即可。
    // 非有限因素的平方也不是正规数，只有失败时才回查优先报告的非法下标。
    if factors.chunks(1024).all(|block| {
        block
            .iter()
            .fold(true, |ok, &x| ok & ((x == 0.) | (x * x).is_normal()))
    }) {
        return Ok(());
    }
    if let Some(index) = factors.iter().position(|x| !x.is_finite()) {
        return Err(Error::NonFiniteFactor { index });
    }
    Err(Error::NumericRange)
}

fn basis(factors: &[f64]) -> impl Iterator<Item = f64> + '_ {
    let interactions = factors
        .iter()
        .enumerate()
        .flat_map(|(i, &x)| factors[i + 1..].iter().map(move |&y| x * y));
    std::iter::once(1.)
        .chain(factors.iter().copied())
        .chain(factors.iter().map(|&x| x * x))
        .chain(interactions)
}

/// 展开一行设计矩阵。依次为常数 1、各因素、各因素平方、按下标对
/// `(i, j)` 字典序排列的交叉项 `xᵢ xⱼ`（`i < j`）。
///
/// # Errors
/// 空输入、非有限因素、非零因素的平方超出正规数范围或无法分配输出时返回错误。
pub fn terms(factors: &[f64]) -> Result<Vec<f64>, Error> {
    let count = term_count(factors.len())?;
    validate(factors)?;
    let mut row = reserve(count)?;
    basis(factors).for_each(|v| row.push(v));
    Ok(row)
}

/// 将行主序的试验因素一次展开为行主序设计矩阵，每行的项序与 [terms] 相同。
/// 输入每行有 `width` 个因素，返回矩阵的列数由 [term_count] 给出。
///
/// ```
/// use cae_fit::{LeastSquares, quadratic};
/// let design = quadratic::design(&[-1., 0., 1.], 1)?;
/// let model = LeastSquares::new(&design, quadratic::term_count(1)?, 1e-12)?;
/// let beta = model.solve(&[3., 1., 3.])?;
/// assert!((quadratic::evaluate(&[0.5], &beta)? - 1.5).abs() < 1e-12);
/// # Ok::<(), cae_fit::Error>(())
/// ```
///
/// # Errors
/// 拒绝空输入、零列、行不完整、非有限因素或超出数值范围的平方。
/// [Error::NonFiniteFactor] 下标对应输入切片位置。输出过大或分配失败返回 [Error::Capacity]。
pub fn design(factors: &[f64], width: usize) -> Result<Vec<f64>, Error> {
    if width == 0 || factors.is_empty() || !factors.len().is_multiple_of(width) {
        return Err(Error::InvalidShape);
    }
    let len = term_count(width)?
        .checked_mul(factors.len() / width)
        .ok_or(Error::Capacity)?;
    validate(factors)?;
    let mut matrix = reserve(len)?;
    // 常见低维试验一次写入一整行，避免逐项检查剩余容量。
    match width {
        1 => {
            for &x in factors {
                matrix.extend_from_slice(&[1., x, x * x]);
            }
        }
        2 => {
            for &[x, y] in factors.as_chunks::<2>().0 {
                matrix.extend_from_slice(&[1., x, y, x * x, y * y, x * y]);
            }
        }
        3 => {
            for &[x, y, z] in factors.as_chunks::<3>().0 {
                matrix.extend_from_slice(&[1., x, y, z, x * x, y * y, z * z, x * y, x * z, y * z]);
            }
        }
        _ => {
            for row in factors.chunks_exact(width) {
                matrix.push(1.);
                matrix.extend_from_slice(row);
                matrix.extend(row.iter().map(|x| x * x));
                for (i, &x) in row.iter().enumerate() {
                    matrix.extend(row[i + 1..].iter().map(|y| x * y));
                }
            }
        }
    }
    Ok(matrix)
}

/// 按 [terms] 的顺序读取系数并求值，不分配堆内存。
///
/// # Errors
/// 因素数或系数个数不合法、输入非有限、非零因素的平方超出正规数范围或点积溢出时返回错误。
pub fn evaluate(factors: &[f64], coefficients: &[f64]) -> Result<f64, Error> {
    if term_count(factors.len())? != coefficients.len() {
        return Err(Error::InvalidShape);
    }
    validate(factors)?;
    let result = crate::compensated_sum(
        basis(factors)
            .zip(coefficients)
            .map(|(value, coefficient)| value * coefficient),
    );
    if result.is_finite() {
        Ok(result)
    } else if let Some(index) = coefficients.iter().position(|x| !x.is_finite()) {
        // 所有系数都参与点积，只有非有限结果需要回查非法系数的位置。
        Err(Error::NonFiniteCoefficient { index })
    } else {
        Err(Error::NumericRange)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_rows_match_single_terms_and_keep_error_priority() -> Result<(), Error> {
        for width in [1, 2, 3, 4, 5, 8, 17] {
            let factors: Vec<_> = (0..3 * width)
                .map(|i| if i % 5 == 0 { -0. } else { i as f64 - 9. })
                .collect();
            let matrix = design(&factors, width)?;
            let cols = term_count(width)?;
            assert_eq!(matrix.len(), 3 * cols);
            for (row, input) in matrix.chunks_exact(cols).zip(factors.chunks_exact(width)) {
                for (value, expected) in row.iter().zip(terms(input)?) {
                    assert_eq!(value.to_bits(), expected.to_bits());
                }
            }
        }
        assert_eq!(
            design(&[f64::MAX, 0., 1., 2., 3., f64::NAN, 4., 5.], 4),
            Err(Error::NonFiniteFactor { index: 5 })
        );
        Ok(())
    }

    #[test]
    fn complete_basis_keeps_lexicographic_pairs() -> Result<(), Error> {
        // 无量纲整数因素，各项和点积均可精确表示。
        let factors = [2., -3., 5.];
        assert_eq!(
            terms(&factors)?,
            [1., 2., -3., 5., 4., 9., 25., -6., 10., -15.]
        );
        assert_eq!(
            evaluate(&factors, &[1., 2., 3., 4., 5., 6., 7., 8., 9., 10.])?,
            157.
        );
        assert_eq!(terms(&[-2.])?, [1., -2., 4.]);
        Ok(())
    }

    #[test]
    fn batch_preserves_rows_and_flat_indices() -> Result<(), Error> {
        let rows = [[1., 2.], [-3., 4.], [0., -1.]];
        let matrix = design(rows.as_flattened(), 2)?;
        for (output, row) in matrix.as_chunks::<6>().0.iter().zip(rows) {
            assert_eq!(output.as_slice(), terms(&row)?);
        }
        assert_eq!(matrix.len(), 18);
        assert_eq!(design(&[], 2), Err(Error::InvalidShape));
        assert_eq!(design(&[1.], 0), Err(Error::InvalidShape));
        assert_eq!(design(&[1.; 3], 2), Err(Error::InvalidShape));
        assert_eq!(
            design(&[1., 2., 3., f64::NAN], 2),
            Err(Error::NonFiniteFactor { index: 3 })
        );
        Ok(())
    }

    #[test]
    fn non_finite_factors_take_priority_across_blocks() {
        let mut factors = vec![0.; 2049];
        factors[0] = f64::MAX;
        factors[1024] = f64::NAN;
        factors[2048] = f64::INFINITY;
        assert_eq!(
            design(&factors, 1),
            Err(Error::NonFiniteFactor { index: 1024 })
        );
    }

    #[test]
    fn invalid_inputs_report_their_positions() {
        assert_eq!(terms(&[]), Err(Error::InvalidShape));
        assert_eq!(term_count(usize::MAX), Err(Error::Capacity));
        assert_eq!(term_count(usize::MAX / 2), Err(Error::Capacity));
        assert_eq!(evaluate(&[2.], &[1., 2.]), Err(Error::InvalidShape));
        assert_eq!(
            terms(&[0., f64::INFINITY]),
            Err(Error::NonFiniteFactor { index: 1 })
        );
        assert_eq!(
            evaluate(&[0.], &[0., 1., f64::NAN]),
            Err(Error::NonFiniteCoefficient { index: 2 })
        );
    }

    #[test]
    fn cancellation_and_overflow_are_distinct() -> Result<(), Error> {
        assert_eq!(evaluate(&[1.], &[1e30, 1., -1e30])?, 1.);
        assert_eq!(terms(&[f64::MAX]), Err(Error::NumericRange));
        assert_eq!(terms(&[1e-170]), Err(Error::NumericRange));
        assert_eq!(
            evaluate(&[1e-170], &[0., 0., 1e300]),
            Err(Error::NumericRange)
        );
        assert_eq!(
            evaluate(&[f64::MAX], &[1., 0., 0.]),
            Err(Error::NumericRange)
        );
        assert_eq!(
            evaluate(&[2.], &[0., f64::MAX, 1.]),
            Err(Error::NumericRange)
        );
        Ok(())
    }
}
