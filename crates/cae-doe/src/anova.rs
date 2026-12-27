//! 等重复完整全因子试验的主效应、双因子交互和纯误差。
//!
//! ```
//! use cae_doe::anova::analyze;
//!
//! let result = analyze(&[2], &[0, 1, 0, 1], &[1., 5., 3., 7.])?;
//! assert_eq!(result.main[0].effects, [-2., 2.]);
//! assert_eq!(result.main[0].f, Some(8.));
//! # Ok::<(), cae_doe::anova::Error>(())
//! ```
use std::fmt;

/// 水平、响应或存储错误。行列下标从零开始。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 因子或样本为空，或矩阵形状与响应数不符。
    InvalidShape,
    /// 因子少于两个水平。
    InvalidLevels { column: usize },
    /// 水平下标越界。
    InvalidEntry { row: usize, column: usize },
    /// 响应非有限。
    NonFinite { row: usize },
    /// 至少有一种水平组合缺失或各组合重复数不同。
    Unbalanced,
    /// 计算超出浮点范围。
    NumericRange,
    /// 表大小溢出或无法分配。
    Capacity,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidShape => f.write_str("invalid factorial matrix dimensions"),
            Self::InvalidLevels { column } => write!(f, "invalid level count in column {column}"),
            Self::InvalidEntry { row, column } => {
                write!(f, "invalid level at row {row}, column {column}")
            }
            Self::NonFinite { row } => write!(f, "non-finite response at row {row}"),
            Self::Unbalanced => f.write_str("expected a balanced full factorial design"),
            Self::NumericRange => f.write_str("ANOVA outside numeric range"),
            Self::Capacity => f.write_str("cannot allocate ANOVA tables"),
        }
    }
}
impl std::error::Error for Error {}

/// 平方和及自由度。
#[derive(Clone, Copy, Debug)]
pub struct Variation {
    /// 响应单位的平方。
    pub ss: f64,
    /// 自由度。
    pub df: usize,
}

/// 各水平相对总体均值的偏差，或扣除两个主效应后的交互偏差。
#[derive(Debug)]
pub struct Term {
    /// 单因子按水平排序，交互项按行优先排序，第二因子变化最快。
    pub effects: Vec<f64>,
    /// 此项解释的变异。
    pub variation: Variation,
    /// 项均方与纯误差均方之比。无重复或纯误差为零时为 None。
    pub f: Option<f64>,
}

/// 平衡全因子结果。三阶及以上交互不计入纯误差。
#[derive(Debug)]
pub struct Analysis {
    /// 总均值。
    pub mean: f64,
    /// 校正总变异。
    pub total: Variation,
    /// 相同水平组合内的变异。
    pub pure_error: Variation,
    /// 按原列号排列的主效应。
    pub main: Vec<Term>,
    /// 按字典序排列的 (第一列，第二列，交互项)。
    pub interactions: Vec<(usize, usize, Term)>,
}

#[derive(Clone, Copy, Default)]
struct Sum {
    high: f64,
    low: f64,
}
impl Sum {
    fn add(&mut self, x: f64) {
        let next = self.high + x;
        let part = next - self.high;
        self.low += (self.high - (next - part)) + (x - part);
        self.high = next;
    }
    // 商的尾数单独保留，组均值落在两个浮点数之间时仍能计算组内偏差。
    fn mean(self, n: usize) -> Result<Self, Error> {
        let count = n as f64;
        let high = finite(self.high / count)?;
        let low = finite(((-high).mul_add(count, self.high) + self.low) / count)?;
        Ok(Self { high, low })
    }
    fn subtract(&mut self, other: Self) {
        self.add(-other.high);
        self.low -= other.low;
    }
    fn value(self) -> f64 {
        self.high + self.low
    }
}

fn finite(x: f64) -> Result<f64, Error> {
    if x.is_finite() {
        Ok(x)
    } else {
        Err(Error::NumericRange)
    }
}

fn storage<T>(n: usize) -> Result<Vec<T>, Error> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| Error::Capacity)?;
    Ok(v)
}

#[derive(Clone, Copy, Default)]
struct Cell {
    count: usize,
    response: Sum,
}

// 首次扫描在编码时按列校验。纯误差复用已验证的输入，不保留逐行编码表。
fn code<const CHECK: bool>(row: usize, xs: &[usize], levels: &[usize]) -> Result<usize, Error> {
    if let [x] = xs {
        if CHECK && *x >= levels[0] {
            return Err(Error::InvalidEntry { row, column: 0 });
        }
        return Ok(*x);
    }
    let mut id = 0;
    for (column, (&x, &q)) in xs.iter().zip(levels).enumerate() {
        if CHECK && x >= q {
            return Err(Error::InvalidEntry { row, column });
        }
        id = id * q + x;
    }
    Ok(id)
}

// 以最大偏差所在的二进制量级缩放，平方后再恢复量级。
fn squares(values: &[f64], weight: usize) -> Result<f64, Error> {
    let scale = values.iter().fold(0_f64, |m, x| m.max(x.abs()));
    if scale == 0. {
        return Ok(0.);
    }
    let scale = f64::from_bits(scale.to_bits() & f64::INFINITY.to_bits()).max(f64::MIN_POSITIVE);
    let inverse = scale.recip();
    let mut sum = Sum::default();
    for &x in values {
        let d = x * inverse;
        sum.add(d * d);
    }
    let ss = finite((sum.value() * weight as f64 * scale) * scale)?;
    if !ss.is_normal() {
        return Err(Error::NumericRange);
    }
    Ok(ss)
}

fn term(effects: Vec<f64>, df: usize, n: usize, pure: Variation) -> Result<Term, Error> {
    let ss = squares(&effects, n / effects.len())?;
    let f = if pure.df == 0 || pure.ss == 0. {
        None
    } else {
        let f = finite((ss / df as f64) / (pure.ss / pure.df as f64))?;
        if ss != 0. && f == 0. {
            return Err(Error::NumericRange);
        }
        Some(f)
    };
    Ok(Term {
        effects,
        variation: Variation { ss, df },
        f,
    })
}

/// 分析行优先的零基水平表，每行一个有限响应。输入行序任意，必须覆盖每种
/// 水平组合且重复次数相同。F 检验要求独立、同方差的正态误差。
///
/// # Errors
/// 拒绝列宽、水平或响应无效、不平衡、分配失败及数值越界。
pub fn analyze(levels: &[usize], matrix: &[usize], responses: &[f64]) -> Result<Analysis, Error> {
    let (k, n) = (levels.len(), responses.len());
    if k == 0 || n == 0 || n.checked_mul(k) != Some(matrix.len()) {
        return Err(Error::InvalidShape);
    }
    let mut strides = storage(k)?;
    let mut size = 1usize;
    for (column, &q) in levels.iter().enumerate() {
        if q < 2 {
            return Err(Error::InvalidLevels { column });
        }
        size = size.checked_mul(q).ok_or(Error::Capacity)?;
    }
    if !n.is_multiple_of(size) {
        return Err(Error::Unbalanced);
    }
    let repeats = n / size;
    let mut stride = size;
    for &q in levels {
        stride /= q;
        strides.push(stride);
    }
    let mut cells = storage(size)?;
    cells.resize(size, Cell::default());
    // 接近浮点上界的常量列应能返回零变异。通常直接累加原值，保留异号相消后的低位。
    let origin = if responses[0].abs() >= f64::MAX / n as f64 {
        responses[0]
    } else {
        0.
    };
    let rows = matrix.chunks_exact(k).zip(responses);
    for (row, (xs, &y)) in rows.clone().enumerate() {
        let id = code::<true>(row, xs, levels)?;
        if !y.is_finite() {
            return Err(Error::NonFinite { row });
        }
        let cell = &mut cells[id];
        if cell.count == repeats {
            return Err(Error::Unbalanced);
        }
        cell.count += 1;
        cell.response.add(y - origin);
    }
    let mut center = Sum::default();
    for cell in &mut cells {
        center.add(cell.response.high);
        center.add(cell.response.low);
        cell.response = cell.response.mean(repeats)?;
    }
    let center = center.mean(n)?;
    let mean = finite(origin + center.value())?;
    let mut offsets = storage(size)?;
    for cell in &cells {
        let v = cell.response;
        offsets.push(finite((v.high - center.high) + (v.low - center.low))?);
    }
    let mut pure = Sum::default();
    if repeats > 1 {
        for (row, (xs, &y)) in rows.enumerate() {
            let cell = &cells[code::<false>(row, xs, levels)?];
            let d = ((y - origin) - cell.response.high) - cell.response.low;
            let square = d * d;
            if d != 0. && !square.is_normal() {
                return Err(Error::NumericRange);
            }
            pure.add(square);
        }
    }
    let pure_error = Variation {
        ss: finite(pure.value())?,
        df: n - size,
    };
    let total = Variation {
        ss: finite(squares(&offsets, repeats)? + pure_error.ss)?,
        df: n - 1,
    };

    // 在压缩后的组合均值上统计边际，每个因子或因子对只保留自己的水平表。
    let mut main: Vec<Term> = storage(k)?;
    let mut interactions = storage(k * (k - 1) / 2)?;
    let mut margins = storage(k)?;
    let mut bins: Vec<Sum> = Vec::new();
    for i in 0..k {
        bins.clear();
        bins.try_reserve(levels[i]).map_err(|_| Error::Capacity)?;
        bins.resize(levels[i], Sum::default());
        for (block, values) in cells.chunks_exact(strides[i]).enumerate() {
            let bin = &mut bins[block % levels[i]];
            for &v in values {
                bin.add(v.response.high);
                bin.low += v.response.low;
            }
        }
        let mut effects = storage(levels[i])?;
        // 先汇总再中心化，避免相反的大响应分别减去小均值时丢失主效应。
        let mut margin = storage(levels[i])?;
        for bin in &bins {
            let mut effect = bin.mean(size / levels[i])?;
            effect.subtract(center);
            effects.push(finite(effect.value())?);
            margin.push(effect);
        }
        margins.push(margin);
        main.push(term(effects, levels[i] - 1, n, pure_error)?);
    }
    for i in 0..k {
        for j in i + 1..k {
            let width = levels[i] * levels[j];
            bins.clear();
            bins.try_reserve(width).map_err(|_| Error::Capacity)?;
            bins.resize(width, Sum::default());
            // 组合按混合进制排列。固定 i 后，j 每隔 stride[j] 个元素变化一次。
            for (block, values) in cells.chunks_exact(strides[i]).enumerate() {
                let start = (block % levels[i]) * levels[j];
                for (sub, chunk) in values.chunks_exact(strides[j]).enumerate() {
                    let bin = &mut bins[start + sub % levels[j]];
                    for &v in chunk {
                        bin.add(v.response.high);
                        bin.low += v.response.low;
                    }
                }
            }
            let mut effects = storage(width)?;
            for (index, bin) in bins.iter().enumerate() {
                let mut effect = bin.mean(size / width)?;
                effect.subtract(center);
                effect.subtract(margins[i][index / levels[j]]);
                effect.subtract(margins[j][index % levels[j]]);
                effects.push(finite(effect.value())?);
            }
            interactions.push((
                i,
                j,
                term(effects, (levels[i] - 1) * (levels[j] - 1), n, pure_error)?,
            ));
        }
    }
    Ok(Analysis {
        mean,
        total,
        pure_error,
        main,
        interactions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Design;

    #[test]
    fn replicated_two_way_decomposition() -> Result<(), Error> {
        // 四组均值为 1,3,5,11，每组两次，相对组均值分别为 ±1。
        let matrix = [0, 0, 0, 1, 1, 0, 1, 1, 1, 1, 1, 0, 0, 1, 0, 0];
        let y = [0., 2., 4., 10., 12., 6., 4., 2.];
        for offset in [0., 1e15] {
            let r = analyze(&[2, 2], &matrix, &y.map(|v| v + offset))?;
            assert_eq!(r.mean, 5. + offset);
            assert_eq!((r.total.ss, r.total.df), (120., 7));
            assert_eq!((r.pure_error.ss, r.pure_error.df), (8., 4));
            assert_eq!(r.main[0].effects, [-3., 3.]);
            assert_eq!(r.main[1].effects, [-2., 2.]);
            assert_eq!(r.main[0].variation.ss, 72.);
            assert_eq!(r.main[1].variation.ss, 32.);
            let (a, b, term) = &r.interactions[0];
            assert_eq!((*a, *b), (0, 1));
            assert_eq!(term.effects, [1., -1., -1., 1.]);
            assert_eq!(term.f, Some(4.));
        }
        Ok(())
    }

    #[test]
    fn mixed_levels_and_higher_order_interaction() -> Result<(), Box<dyn std::error::Error>> {
        let d = Design::full_factorial(&[2, 3, 2])?;
        let mut x = [0; 36];
        d.rows_into(0, &mut x)?;
        let y: Vec<_> = x
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&[i, j, k]| {
                let (a, b, c) = (i as f64 * 2. - 1., j as f64 - 1., k as f64 * 2. - 1.);
                5. + a + b * c + 2. * a * b * c
            })
            .collect();
        let r = analyze(&[2, 3, 2], &x, &y)?;
        assert_eq!(r.pure_error.df, 0);
        assert_eq!(r.main[0].f, None);
        assert_eq!(r.main[0].variation.ss, 12.);
        assert_eq!(r.total.ss, 52.);
        let (i, j, bc) = &r.interactions[2];
        assert_eq!((*i, *j, bc.variation.df), (1, 2, 2));
        assert_eq!(bc.variation.ss, 8.);
        assert_eq!(r.interactions[0].2.variation.ss, 0.);
        Ok(())
    }

    #[test]
    fn small_effect_after_cancellation() -> Result<(), Error> {
        for (x, y) in [
            ([0, 0, 1, 1], [1e18, -1e18, 1., 1.]),
            ([1, 1, 0, 0], [1., 1., -1e18, 1e18]),
        ] {
            let r = analyze(&[2], &x, &y)?;
            assert_eq!(r.mean, 0.5);
            assert_eq!(r.main[0].effects, [-0.5, 0.5]);
            assert_eq!(r.main[0].variation.ss, 1.);
        }
        let r = analyze(&[2, 2], &[0, 0, 0, 1, 1, 0, 1, 1], &[1e18, -1e18, 1., 1.])?;
        assert_eq!(r.main[0].effects, [-0.5, 0.5]);
        assert_eq!(r.main[0].variation.ss, 1.);
        let constant = analyze(&[2], &[0, 1, 0, 1], &[f64::MAX; 4])?;
        assert_eq!(constant.total.ss, 0.);
        assert_eq!(constant.main[0].f, None);
        let y = 1e16;
        let r = analyze(&[2], &[0, 0, 1, 1], &[y, y + 2., y + 2., y + 4.])?;
        assert_eq!(r.main[0].effects, [-1., 1.]);
        assert_eq!(r.pure_error.ss, 4.);
        Ok(())
    }

    #[test]
    fn mixed_radix_validation_precedes_response_and_balance() {
        let mut matrix = [0, 0, 0].repeat(12);
        let mut responses = [0.; 12];
        responses[1] = f64::NAN;
        matrix[4] = usize::MAX;
        matrix[5] = 2;
        assert_eq!(
            analyze(&[2, 3, 2], &matrix, &responses).err(),
            Some(Error::InvalidEntry { row: 1, column: 1 })
        );
        matrix[4] = 0;
        matrix[5] = 0;
        assert_eq!(
            analyze(&[2, 3, 2], &matrix, &responses).err(),
            Some(Error::NonFinite { row: 1 })
        );
    }

    #[test]
    fn shape_balance_and_range_checks() {
        assert_eq!(analyze(&[], &[], &[]).err(), Some(Error::InvalidShape));
        assert_eq!(
            analyze(&[1], &[0], &[1.]).err(),
            Some(Error::InvalidLevels { column: 0 })
        );
        assert_eq!(
            analyze(&[2], &[0, 2], &[0.; 2]).err(),
            Some(Error::InvalidEntry { row: 1, column: 0 })
        );
        assert_eq!(
            analyze(&[2], &[0, 0], &[1.; 2]).err(),
            Some(Error::Unbalanced)
        );
        assert_eq!(analyze(&[2], &[0], &[1.]).err(), Some(Error::Unbalanced));
        assert_eq!(
            analyze(&[2], &[0, 1], &[1., f64::NAN]).err(),
            Some(Error::NonFinite { row: 1 })
        );
        assert_eq!(
            analyze(&[2], &[0, 1], &[f64::MAX, -f64::MAX]).err(),
            Some(Error::NumericRange)
        );
        assert_eq!(
            analyze(&[2], &[0, 0, 1, 1], &[1e150, -1e150, 1e-150, 1e-150]).err(),
            Some(Error::NumericRange)
        );
        assert_eq!(
            analyze(&[usize::MAX, 2], &[0, 0], &[0.]).err(),
            Some(Error::Capacity)
        );
    }
}
