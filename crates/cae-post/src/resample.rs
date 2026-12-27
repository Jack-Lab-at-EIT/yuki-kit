//! 单调坐标上的分段线性重采样。只在闭定义域内插值，不外推。
//!
//! ```
//! use cae_post::resample::{Curve, align};
//!
//! let a = Curve::new(&[0., 2.], &[2., 6.])?;
//! let b = Curve::new(&[1., 3.], &[0., 2.])?;
//! assert_eq!(a.sample(&[0.5, 1.5])?, [3., 5.]);
//! let result = align(a, b)?;
//! assert_eq!(result.coordinates, [1., 2.]);
//! assert_eq!(result.left, [4., 6.]);
//! assert_eq!(result.right, [0., 1.]);
//! # Ok::<(), cae_post::resample::Error>(())
//! ```

use crate::blend;
use std::{fmt, ops::Range};

/// 输入或分配错误。下标从零开始。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 坐标与数值列长度不同。
    LengthMismatch { coordinates: usize, values: usize },
    /// 空曲线没有定义域。
    Empty,
    /// 坐标非有限或未严格递增。
    InvalidCoordinate { index: usize },
    /// 样本值非有限。
    NonFiniteValue { index: usize },
    /// 查询坐标非有限或小于上一查询坐标。
    InvalidTarget { index: usize },
    /// 查询坐标在定义域外。
    OutOfRange { index: usize },
    /// 两条曲线的闭定义域不相交。
    NoOverlap,
    /// 输出分配失败。
    Capacity,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LengthMismatch {
                coordinates,
                values,
            } => write!(f, "{coordinates} coordinates for {values} values"),
            Self::Empty => f.write_str("empty curve"),
            Self::InvalidCoordinate { index } => write!(f, "invalid coordinate at index {index}"),
            Self::NonFiniteValue { index } => write!(f, "non-finite value at index {index}"),
            Self::InvalidTarget { index } => write!(f, "invalid target at index {index}"),
            Self::OutOfRange { index } => write!(f, "target at index {index} outside curve domain"),
            Self::NoOverlap => f.write_str("disjoint curve domains"),
            Self::Capacity => f.write_str("cannot allocate resampled data"),
        }
    }
}
impl std::error::Error for Error {}

/// 借用已校验的坐标与样本列，支持单点曲线。
#[derive(Clone, Copy, Debug)]
pub struct Curve<'a> {
    x: &'a [f64],
    y: &'a [f64],
}

impl<'a> Curve<'a> {
    /// 校验两列，每行先检查坐标，再检查样本值。
    ///
    /// # Errors
    /// 拒绝长度不同、空列、非有限数据和未严格递增的坐标。
    pub fn new(coordinates: &'a [f64], values: &'a [f64]) -> Result<Self, Error> {
        if coordinates.len() != values.len() {
            return Err(Error::LengthMismatch {
                coordinates: coordinates.len(),
                values: values.len(),
            });
        }
        if coordinates.is_empty() {
            return Err(Error::Empty);
        }
        if !coordinates[0].is_finite() {
            return Err(Error::InvalidCoordinate { index: 0 });
        }
        if !values[0].is_finite() {
            return Err(Error::NonFiniteValue { index: 0 });
        }
        // 每块带上前一行。严格递增且末端有限即可排除块内的无穷和 NaN。
        const BLOCK: usize = 1024;
        for (block, ys) in values[1..].chunks(BLOCK).enumerate() {
            let start = block * BLOCK;
            let xs = &coordinates[start..=start + ys.len()];
            let mut valid = xs[ys.len()].is_finite();
            for (pair, y) in xs.windows(2).zip(ys) {
                valid &= (pair[0] < pair[1]) & y.is_finite();
            }
            if !valid {
                // 两列以行号为先，同一行先报坐标错误。
                for (i, (pair, y)) in xs.windows(2).zip(ys).enumerate() {
                    let index = start + i + 1;
                    if !pair[1].is_finite() || pair[1] <= pair[0] {
                        return Err(Error::InvalidCoordinate { index });
                    }
                    if !y.is_finite() {
                        return Err(Error::NonFiniteValue { index });
                    }
                }
            }
        }
        Ok(Self {
            x: coordinates,
            y: values,
        })
    }

    fn end(&self) -> f64 {
        self.x[self.x.len() - 1]
    }

    /// 按非递减坐标批量插值。允许重复查询和空查询，命中节点时返回原始值。
    ///
    /// # Errors
    /// 返回首个非法查询的位置，或输出分配错误。失败时不返回部分结果。
    pub fn sample(&self, targets: &[f64]) -> Result<Vec<f64>, Error> {
        // 稀疏查询按跨度跳过中间节点。分开编译，避免在密集查询的内层反复判断。
        if self.x.len() >= targets.len().saturating_mul(128) {
            self.sample_by::<true>(targets)
        } else {
            self.sample_by::<false>(targets)
        }
    }

    fn sample_by<const SPARSE: bool>(&self, targets: &[f64]) -> Result<Vec<f64>, Error> {
        let mut out = storage(targets.len())?;
        let Some(&first) = targets.first() else {
            return Ok(out);
        };
        // 复用已验证的公共前缀。后续查询可重复最后一个节点，也可能逆序。
        let prefix = if SPARSE {
            0
        } else {
            shared_prefix(self.x, targets)
        };
        if prefix == targets.len() {
            out.extend_from_slice(self.y);
            return Ok(out);
        }
        let (mut right, mut last) = if prefix == 0 {
            (self.x.partition_point(|&x| x < first), f64::NEG_INFINITY)
        } else {
            out.extend_from_slice(&self.y[..prefix]);
            (prefix - 1, self.x[prefix - 1])
        };
        for (offset, &target) in targets[prefix..].iter().enumerate() {
            let index = offset + prefix;
            if !target.is_finite() | (target < last) {
                return Err(Error::InvalidTarget { index });
            }
            if (target < self.x[0]) | (target > self.end()) {
                return Err(Error::OutOfRange { index });
            }
            if SPARSE {
                right = self.sparse_right(right, target);
            } else {
                while self.x[right] < target {
                    right += 1;
                }
            }
            out.push(if target == self.x[right] {
                self.y[right]
            } else {
                self.between_nodes(right, target)
            });
            last = target;
        }
        Ok(out)
    }

    // 先处理重复查询和相邻区间。目标不超过末节点，故向前一步不会越界。
    #[inline]
    fn sparse_right(&self, mut right: usize, target: f64) -> usize {
        if self.x[right] >= target {
            return right;
        }
        right += 1;
        if self.x[right] >= target {
            return right;
        }
        // 指数探测后只二分最后一段。探测步长至多为节点数的两倍。
        let mut step = 2;
        while self.x.get(right + step).is_some_and(|&x| x < target) {
            right += step;
            step *= 2;
        }
        let end = (right + step).min(self.x.len());
        right + self.x[right..end].partition_point(|&x| x < target)
    }

    fn between_nodes(&self, right: usize, target: f64) -> f64 {
        interpolate(
            self.x[right - 1],
            self.x[right],
            self.y[right - 1],
            self.y[right],
            target,
        )
    }

    // 并集已包含公共区间内的每个节点。命中时只需前进一步，其他查询必在相邻节点之间。
    fn aligned_values(
        &self,
        range: Range<usize>,
        targets: &[f64],
        prefix: usize,
    ) -> Result<Vec<f64>, Error> {
        // 节点严格递增，区间内的节点数与并集相同，说明这一列无需插值。
        if range.len() == targets.len() {
            return copied(&self.y[range]);
        }
        let mut out = storage(targets.len())?;
        out.extend_from_slice(&self.y[..prefix]);
        let mut right = range.start + prefix;
        for &target in &targets[prefix..] {
            if target == self.x[right] {
                out.push(self.y[right]);
                right += 1;
            } else {
                out.push(self.between_nodes(right, target));
            }
        }
        Ok(out)
    }

    fn between(&self, low: f64, high: f64) -> Range<usize> {
        let start = if self.x[0] == low {
            0
        } else {
            self.x.partition_point(|&x| x < low)
        };
        let end = if self.end() == high {
            self.x.len()
        } else {
            self.x.partition_point(|&x| x <= high)
        };
        start..end
    }
}

// 只对等长轴尝试。逐位比较以保留并集对正负零的取值规则。
#[inline]
fn shared_prefix(a: &[f64], b: &[f64]) -> usize {
    if a.len() != b.len() {
        return 0;
    }
    if std::ptr::eq(a, b) {
        return a.len();
    }
    if a.first() != b.first() {
        return 0;
    }
    let mut prefix = 0;
    for (xs, ys) in a.chunks(256).zip(b.chunks(256)) {
        let same = xs
            .iter()
            .zip(ys)
            .fold(true, |same, (x, y)| same & (x.to_bits() == y.to_bits()));
        if !same {
            return prefix
                + xs.iter()
                    .zip(ys)
                    .take_while(|(x, y)| x.to_bits() == y.to_bits())
                    .count();
        }
        prefix += xs.len();
    }
    prefix
}

fn copied(values: &[f64]) -> Result<Vec<f64>, Error> {
    let mut out = storage(values.len())?;
    out.extend_from_slice(values);
    Ok(out)
}

fn storage(len: usize) -> Result<Vec<f64>, Error> {
    let mut v = Vec::new();
    v.try_reserve_exact(len).map_err(|_| Error::Capacity)?;
    Ok(v)
}

// 从更近的一端算权重，避免靠近高端时权重过早舍入到 1。
fn interpolate(lo: f64, hi: f64, a: f64, b: f64, x: f64) -> f64 {
    let left = x - lo;
    let right = hi - x;
    // 大跨度跨零时两端距离可能舍入为相等，保留相对中点的微小偏移。
    if lo < 0. && hi > 0. && left == right {
        return shifted(a.midpoint(b), x - lo.midpoint(hi), lo, hi, a, b);
    }
    let (a, b, offset) = if left <= right {
        (a, b, left)
    } else {
        (b, a, right)
    };
    let span = hi - lo;
    let (width, distance) = if span.is_finite() {
        (span, offset)
    } else {
        (hi * 0.5 - lo * 0.5, offset * 0.5)
    };
    let t = distance / width;
    if t < f64::MIN_POSITIVE {
        return shifted(a, offset, lo, hi, a, b);
    }
    blend(a, b, t)
}

// 对接近端点或中点的微小偏移，按尺度选择乘除顺序。
#[cold]
fn shifted(base: f64, offset: f64, lo: f64, hi: f64, a: f64, b: f64) -> f64 {
    if offset == 0. {
        return base;
    }
    let span = hi - lo;
    let (delta, width) = if span.is_finite() && (b - a).is_finite() {
        (b - a, span)
    } else {
        (b * 0.5 - a * 0.5, hi * 0.5 - lo * 0.5)
    };
    let slope = delta / width;
    if slope.is_normal() {
        return slope.mul_add(offset, base);
    }
    let ratio = offset / width;
    if slope.is_infinite() && !ratio.is_normal() {
        // 斜率溢出且比例下溢，此时宽度至多为 1，先乘可避免比例舍入。
        base + (delta * offset) / width
    } else {
        ratio.mul_add(delta, base)
    }
}

/// 两条曲线在同一组坐标上的值，三列等长。
#[derive(Debug, Clone, PartialEq)]
pub struct Aligned {
    /// 公共闭区间内两组原始坐标的有序并集，完全相等的坐标只保留一次。
    pub coordinates: Vec<f64>,
    /// 第一条曲线的插值结果。
    pub left: Vec<f64>,
    /// 第二条曲线的插值结果。
    pub right: Vec<f64>,
}

/// 对齐两条使用同一坐标系的曲线。仅相接时保留接触点。
///
/// # Errors
/// 定义域不相交或输出分配失败时返回错误。
pub fn align(left: Curve<'_>, right: Curve<'_>) -> Result<Aligned, Error> {
    let prefix = shared_prefix(left.x, right.x);
    if prefix == left.x.len() {
        return Ok(Aligned {
            coordinates: copied(left.x)?,
            left: copied(left.y)?,
            right: copied(right.y)?,
        });
    }
    let low = left.x[0].max(right.x[0]);
    let high = left.end().min(right.end());
    if low > high {
        return Err(Error::NoOverlap);
    }
    let left_range = left.between(low, high);
    let right_range = right.between(low, high);
    let mut a = &left.x[left_range.clone()];
    let mut b = &right.x[right_range.clone()];
    let mut coordinates = storage(a.len() + b.len() - prefix)?;
    // 共同起点使前缀完全落在公共闭区间内。
    coordinates.extend_from_slice(&a[..prefix]);
    a = &a[prefix..];
    b = &b[prefix..];
    while let (Some(&u), Some(&v)) = (a.first(), b.first()) {
        if u < v {
            coordinates.push(u);
            a = &a[1..];
        } else if v < u {
            coordinates.push(v);
            b = &b[1..];
        } else {
            coordinates.push(u.min(v));
            a = &a[1..];
            b = &b[1..];
        }
    }
    coordinates.extend_from_slice(a);
    coordinates.extend_from_slice(b);
    Ok(Aligned {
        left: left.aligned_values(left_range, &coordinates, prefix)?,
        right: right.aligned_values(right_range, &coordinates, prefix)?,
        coordinates,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_validation_preserves_row_and_column_priority() {
        let mut x: Vec<_> = (0..2050).map(f64::from).collect();
        let mut y = x.clone();
        x[1025] = x[1024];
        y[1024] = f64::NAN;
        y[1025] = f64::INFINITY;
        assert_eq!(
            Curve::new(&x, &y).err(),
            Some(Error::NonFiniteValue { index: 1024 })
        );
        y[1024] = 0.;
        assert_eq!(
            Curve::new(&x, &y).err(),
            Some(Error::InvalidCoordinate { index: 1025 })
        );
        x[1025] = 1025.;
        y[1025] = 0.;
        x[2049] = f64::INFINITY;
        assert_eq!(
            Curve::new(&x, &y).err(),
            Some(Error::InvalidCoordinate { index: 2049 })
        );
        y[4] = f64::NAN;
        x[5] = f64::NAN;
        assert_eq!(
            Curve::new(&x, &y).err(),
            Some(Error::NonFiniteValue { index: 4 })
        );
    }

    #[test]
    fn prefix_keeps_the_previous_query_and_original_error_index() -> Result<(), Error> {
        let x: Vec<_> = (0..259).map(f64::from).collect();
        let mut y = x.clone();
        y[255] = -0.;
        let curve = Curve::new(&x, &y)?;
        let mut queries = x.clone();
        queries[256] = 255.;
        let sampled = curve.sample(&queries)?;
        assert_eq!(sampled[256].to_bits(), (-0_f64).to_bits());
        assert_eq!(sampled[257], 257.);
        queries[257] = f64::NAN;
        assert_eq!(
            curve.sample(&queries),
            Err(Error::InvalidTarget { index: 257 })
        );
        queries[256] = -1.;
        assert_eq!(
            curve.sample(&queries),
            Err(Error::InvalidTarget { index: 256 })
        );
        queries[256] = 259.;
        assert_eq!(
            curve.sample(&queries),
            Err(Error::OutOfRange { index: 256 })
        );
        Ok(())
    }

    #[test]
    fn prefix_stays_in_the_overlap_when_one_tail_is_clipped() -> Result<(), Error> {
        let a = Curve::new(&[0., 1., 2., 3.], &[9., -0., 2., 3.])?;
        let b = Curve::new(&[0., 1., 5., 6.], &[8., 2., 6., 7.])?;
        for (left, right) in [(a, b), (b, a)] {
            let report = align(left, right)?;
            assert_eq!(report.coordinates, [0., 1., 2., 3.]);
            assert_eq!(report.left, left.sample(&report.coordinates)?);
            assert_eq!(report.right, right.sample(&report.coordinates)?);
        }
        assert_eq!(align(a, b)?.right, [8., 2., 3., 4.]);
        assert_eq!(align(a, b)?.left[1].to_bits(), (-0_f64).to_bits());
        Ok(())
    }

    #[test]
    fn late_axis_difference_requires_interpolation() -> Result<(), Error> {
        let x: Vec<_> = (0..1026).map(f64::from).collect();
        let mut other = x.clone();
        other[1024] -= 0.25;
        let curve = Curve::new(&x, &x)?;
        assert_eq!(curve.sample(&other)?, other);
        let aligned = align(curve, Curve::new(&other, &other)?)?;
        assert_eq!(aligned.coordinates.len(), x.len() + 1);
        assert_eq!(
            &aligned.coordinates[1023..],
            &[1023., 1023.75, 1024., 1025.]
        );
        Ok(())
    }

    #[test]
    fn identical_axes_preserve_bits_and_distinct_values() -> Result<(), Error> {
        let x = [-1., -0., 1.];
        let y = [1., -0., 3.];
        let curve = Curve::new(&x, &y)?;
        let copy = x.to_vec();
        for axis in [&x[..], &copy] {
            assert_eq!(curve.sample(axis)?[1].to_bits(), (-0_f64).to_bits());
            let result = align(curve, Curve::new(axis, &[4., 5., 6.])?)?;
            assert_eq!(result.coordinates[1].to_bits(), (-0_f64).to_bits());
            assert_eq!(result.left[1].to_bits(), (-0_f64).to_bits());
            assert_eq!(result.right, [4., 5., 6.]);
        }
        assert_eq!(shared_prefix(&x, &[-1., 0., 1.]), 1);
        assert_eq!(curve.sample(&[-1., 0.5, 1.])?, [1., 1.5, 3.]);
        assert_eq!(
            curve.sample(&[-1., f64::NAN, 1.]),
            Err(Error::InvalidTarget { index: 1 })
        );
        Ok(())
    }

    #[test]
    fn sparse_queries_keep_exact_nodes_repeats_and_first_error() -> Result<(), Error> {
        let x: Vec<_> = (0..2048).map(f64::from).collect();
        let mut y = x.clone();
        y[511] = -0.;
        let curve = Curve::new(&x, &y)?;
        let targets = [0., 0.5, 2., 511., 511., 512., 1023.5, 2047.];
        let out = curve.sample(&targets)?;
        assert_eq!(out, curve.sample_by::<false>(&targets)?);
        assert_eq!(out[3].to_bits(), (-0_f64).to_bits());
        assert_eq!(out[4].to_bits(), (-0_f64).to_bits());
        assert_eq!(
            curve.sample(&[1., 2047., 2046., f64::NAN]),
            Err(Error::InvalidTarget { index: 2 })
        );
        assert_eq!(
            curve.sample(&[0., 2048.]),
            Err(Error::OutOfRange { index: 1 })
        );
        Ok(())
    }

    #[test]
    fn ordered_queries_and_unordered_values() -> Result<(), Error> {
        let curve = Curve::new(&[0., 1., 4., 6.], &[1., 3., 0., 2.])?;
        assert_eq!(
            curve.sample(&[0., 0.5, 1., 1., 3., 5., 6.])?,
            [1., 2., 3., 3., 1., 1., 2.]
        );
        assert_eq!(curve.sample(&[5.])?, [1.]);
        assert!(curve.sample(&[])?.is_empty());
        Ok(())
    }

    #[test]
    fn align_clips_merges_and_preserves_shared_knots() -> Result<(), Error> {
        let a = Curve::new(&[0., 1., 3., 4.], &[0., 2., 6., 8.])?;
        let b = Curve::new(&[1., 2., 3., 5.], &[1., 0., 1., 3.])?;
        let output = align(a, b)?;
        assert_eq!(output.coordinates, [1., 2., 3., 4.]);
        assert_eq!(output.left, [2., 4., 6., 8.]);
        assert_eq!(output.right, [1., 0., 1., 2.]);
        assert_eq!(align(b, a)?.left, output.right);
        let one = Curve::new(&[2.], &[6.])?;
        assert_eq!(align(a, one)?.left, [4.]);
        let next = Curve::new(&[4., 6.], &[0., 2.])?;
        assert_eq!(align(a, next)?.coordinates, [4.]);
        assert_eq!(align(one, next), Err(Error::NoOverlap));
        Ok(())
    }

    #[test]
    fn alignment_matches_sampling_with_clipped_dense_and_empty_ranges() -> Result<(), Error> {
        let dense = Curve::new(&[-2., -1., 0., 1., 2.], &[4., 1., -0., 1., 4.])?;
        let sparse = Curve::new(&[-10., 10.], &[-1., 1.])?;
        let subset = Curve::new(&[-1., 1.], &[-0., 3.])?;
        for (a, b) in [(dense, sparse), (subset, dense), (dense, dense)] {
            let report = align(a, b)?;
            for (curve, actual) in [(a, report.left), (b, report.right)] {
                let expected = curve.sample(&report.coordinates)?;
                assert_eq!(actual.len(), expected.len());
                for (x, y) in actual.iter().zip(expected) {
                    assert_eq!(x.to_bits(), y.to_bits());
                }
            }
        }
        Ok(())
    }

    #[test]
    fn interpolation_spans_extremes() -> Result<(), Error> {
        const M: f64 = f64::MAX;
        let tiny = f64::from_bits(1);
        let identity = Curve::new(&[0., M], &[0., M])?;
        assert_eq!(identity.sample(&[tiny])?, [tiny]);
        let symmetric = Curve::new(&[-M, M], &[-M, M])?;
        assert_eq!(
            symmetric.sample(&[-M, -1., 0., 1., M])?,
            [-M, -1., 0., 1., M]
        );
        let reverse = Curve::new(&[-M, 0.], &[-M, 0.])?;
        assert_eq!(reverse.sample(&[-1.])?, [-1.]);
        Ok(())
    }

    #[test]
    fn finite_offsets_with_overflowing_slope() -> Result<(), Error> {
        let tiny = f64::from_bits(1);
        let rising = Curve::new(&[0., 0.4], &[0., f64::MAX])?;
        assert_eq!(rising.sample(&[tiny])?, [(tiny * f64::MAX) / 0.4]);
        let falling = Curve::new(&[-0.4, 0.], &[f64::MAX, 0.])?;
        assert_eq!(falling.sample(&[-tiny])?, [(tiny * f64::MAX) / 0.4]);
        let crossing = Curve::new(&[-1e-20, 1e-20], &[-1e300, 1e300])?;
        let values = crossing.sample(&[-1e-40, 0., 1e-40])?;
        // 两次乘除及十进制常量转换的舍入误差。
        assert!((values[2] / 1e280 - 1.).abs() <= 4. * f64::EPSILON);
        assert_eq!(values[0], -values[2]);
        assert_eq!(values[1], 0.);
        Ok(())
    }

    #[test]
    fn invalid_curves_and_queries() -> Result<(), Error> {
        assert_eq!(Curve::new(&[], &[]).err(), Some(Error::Empty));
        assert_eq!(
            Curve::new(&[], &[1.]).err(),
            Some(Error::LengthMismatch {
                coordinates: 0,
                values: 1
            })
        );
        for x in [0., -1., f64::NAN] {
            assert_eq!(
                Curve::new(&[0., x], &[0., 0.]).err(),
                Some(Error::InvalidCoordinate { index: 1 })
            );
        }
        assert_eq!(
            Curve::new(&[0.], &[f64::INFINITY]).err(),
            Some(Error::NonFiniteValue { index: 0 })
        );
        let curve = Curve::new(&[0., 1.], &[0., 1.])?;
        for x in [0., f64::NAN] {
            assert_eq!(
                curve.sample(&[1., x]),
                Err(Error::InvalidTarget { index: 1 })
            );
        }
        for x in [-1., 2.] {
            assert_eq!(curve.sample(&[x]), Err(Error::OutOfRange { index: 0 }));
        }
        Ok(())
    }
}
