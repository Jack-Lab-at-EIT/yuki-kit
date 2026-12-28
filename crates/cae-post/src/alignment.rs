//! 加权三维位移拟合。输入为一一对应的参考点和位移，不需要单元或表面信息。
mod residuals;
mod rotation;
use crate::sum::Sum;
use std::{fmt, num::NonZeroUsize, ops::Range};

/// 三维直角坐标，分量依次为 x、y、z。
pub type Vector = [f64; 3];

/// 要从位移中扣除的整体运动。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 平移和旋转。允许平面点集。
    Rigid,
    /// 平移、旋转和正的均匀缩放。要求互协方差有完整的三维支撑。
    Similarity,
}

/// 表达残余位移的坐标系。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    /// 保持变形后观测到的方向。
    Deformed,
    /// 用拟合旋转的转置转回参考方向，不改变残差长度。
    Reference,
}

/// 拟合或求残差时的错误。样本编号从零开始。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 坐标、位移和可选权重数组未对齐。
    LengthMismatch,
    /// 坐标或位移含非有限分量。
    InvalidSample { index: usize },
    /// 权重为负或非有限。
    InvalidWeight { index: usize },
    /// 有效样本不足，或互协方差不满足所选模式的秩要求。
    Degenerate,
    /// 三维拟合发生镜像翻转。
    Reflection,
    /// 正交迭代未在上限内收敛。
    NoConvergence,
    /// 向量差、缩放或结果超出数值范围。
    NumericRange,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LengthMismatch => f.write_str("point, displacement and weight lengths differ"),
            Self::InvalidSample { index } => {
                write!(f, "nonfinite point or displacement at {index}")
            }
            Self::InvalidWeight { index } => write!(f, "invalid weight at {index}"),
            Self::Degenerate => f.write_str("insufficient independent directions for alignment"),
            Self::Reflection => f.write_str("alignment would reverse orientation"),
            Self::NoConvergence => f.write_str("alignment did not converge"),
            Self::NumericRange => f.write_str("alignment outside numeric range"),
        }
    }
}
impl std::error::Error for Error {}

/// 只保存整体运动，可用于同一坐标系下的任意观测点。
#[derive(Clone, Copy)]
pub struct Fit {
    rotation: [Vector; 3],
    // sR − I 只计算一次，供所有观测点复用。
    correction: [Vector; 3],
    scale: f64,
    anchor: Vector,
    anchor_shift: Vector,
    center: Vector,
    shift: Vector,
}

impl Fit {
    #[inline]
    fn residual_vector(&self, point: Vector, displacement: Vector, frame: Frame) -> Vector {
        let x = sub(sub(point, self.anchor), self.center);
        let u = sub(sub(displacement, self.anchor_shift), self.shift);
        // 直接求 (sR − I)x，不把微小的位移加到远离原点的坐标上。
        let rest: Vector = std::array::from_fn(|i| u[i] - dot(self.correction[i], x));
        match frame {
            Frame::Deformed => rest,
            Frame::Reference => std::array::from_fn(|i| dot(self.rotation.map(|row| row[i]), rest)),
        }
    }

    /// 按输入顺序扣除整体运动。允许空切片，观测点无需参与拟合。
    ///
    /// # Errors
    /// 两个切片不等长时返回 [Error::LengthMismatch]。按首个失败点报告
    /// [Error::InvalidSample]（切片内的编号）或 [Error::NumericRange]，不返回部分结果。
    #[inline]
    pub fn residuals(
        &self,
        points: &[Vector],
        displacements: &[Vector],
        frame: Frame,
    ) -> Result<Vec<Vector>, Error> {
        if points.len() != displacements.len() {
            return Err(Error::LengthMismatch);
        }
        // 已知输出长度。正常路径连续写出，失败时才定位第一个非有限结果。
        let mut invalid = false;
        let output: Vec<_> = points
            .iter()
            .zip(displacements)
            .map(|(&p, &u)| {
                let v = self.residual_vector(p, u, frame);
                invalid |= !v.into_iter().all(f64::is_finite);
                v
            })
            .collect();
        if invalid {
            if let Some(i) = output
                .iter()
                .position(|v| !v.iter().copied().all(f64::is_finite))
            {
                check_sample(points[i], displacements[i], i)?;
            }
            return Err(Error::NumericRange);
        }
        Ok(output)
    }

    /// 从参考方向到变形方向的正旋转，按行存放。
    pub fn rotation(&self) -> [Vector; 3] {
        self.rotation
    }

    /// 整体缩放比。刚体模式恒为 1。
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// 在给定点扣除整体运动，返回指定坐标系中的残余位移。
    ///
    /// # Errors
    /// 单点输入非有限时返回 [Error::InvalidSample]（编号 0），计算越界时返回 [Error::NumericRange]。
    #[inline]
    pub fn residual(
        &self,
        point: Vector,
        displacement: Vector,
        frame: Frame,
    ) -> Result<Vector, Error> {
        let result = self.residual_vector(point, displacement, frame);
        // 所有输入分量都参与残差计算，非有限输入会传递到结果。
        if result.into_iter().all(f64::is_finite) {
            Ok(result)
        } else {
            check_sample(point, displacement, 0)?;
            Err(Error::NumericRange)
        }
    }
}

#[inline]
fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline]
fn sub(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|i| a[i] - b[i])
}
fn max_abs(a: Vector) -> f64 {
    a.into_iter().map(f64::abs).fold(0., f64::max)
}
fn check_sample(p: Vector, u: Vector, index: usize) -> Result<(), Error> {
    if p.into_iter().chain(u).all(f64::is_finite) {
        Ok(())
    } else {
        Err(Error::InvalidSample { index })
    }
}
fn finite(v: Vector) -> Result<Vector, Error> {
    if v.into_iter().all(f64::is_finite) {
        Ok(v)
    } else {
        Err(Error::NumericRange)
    }
}

/// 以加权最小二乘拟合从参考点到变形点的整体运动。位移和参考坐标须同单位。
/// 省略权重时各点等权。零权重样本仍校验有限性，但不参与拟合。
///
/// # Errors
/// 拒绝长度不匹配、非有限样本、非法权重、秩不足和镜像。数值越界或未收敛时不返回部分解。
pub fn fit(
    points: &[Vector],
    displacements: &[Vector],
    weights: Option<&[f64]>,
    mode: Mode,
) -> Result<Fit, Error> {
    fit_with_threads(points, displacements, weights, mode, NonZeroUsize::MIN)
}

/// 与 [fit] 求解相同的加权最小二乘问题，预算包含调用线程。
/// 大样本且预算大于一时，按固定块序合并补偿和，末位舍入可能与串行不同。
/// 工作线程启动失败时，由调用线程和已启动的线程处理剩余分块。
///
/// # Errors
/// 与 [fit] 相同，样本和权重错误均使用原始下标。
pub fn fit_with_threads(
    points: &[Vector],
    displacements: &[Vector],
    weights: Option<&[f64]>,
    mode: Mode,
    threads: NonZeroUsize,
) -> Result<Fit, Error> {
    if points.len() != displacements.len() || weights.is_some_and(|w| w.len() != points.len()) {
        return Err(Error::LengthMismatch);
    }
    let plan = Plan::new(points.len(), threads);
    let samples = |r: Range<usize>| {
        points[r.clone()]
            .iter()
            .copied()
            .zip(displacements[r].iter().copied())
    };
    // 参与求解的非有限分量会传入均值，失败时再按输入顺序恢复首错。
    let diagnose = |len: usize, error| {
        samples(0..len)
            .enumerate()
            .find_map(|(i, (p, u))| check_sample(p, u, i).err())
            .unwrap_or(error)
    };
    let equal = || {
        plan.solve(|r| samples(r).map(|(p, u)| (p, u, 1.)), None, mode)
            .map_err(|e| diagnose(points.len(), e))
    };
    let Some(weights) = weights else {
        return equal();
    };
    // 正权重除以同一个最大值，最小正权重归一化后为正规数即可排除整组下溢。
    // 样本错误仍优先于数值范围错误。
    let check_range = |min: f64, max: f64| {
        if (min / max).is_normal() {
            Ok(())
        } else {
            Err(diagnose(points.len(), Error::NumericRange))
        }
    };
    let weighted = |r: Range<usize>| {
        samples(r.clone())
            .zip(&weights[r])
            .map(|((p, u), &w)| (p, u, w))
    };
    if let Some((min, max, start)) = dense_range(weights) {
        // 相同的正权重归一化后全为 1，首点即锚点。
        if min == max {
            return equal();
        }
        check_range(min, max)?;
        if let Some(offset) = weights[start..].iter().position(|&w| w == max) {
            let i = start + offset;
            let anchor = (points[i], displacements[i], max);
            return plan
                .solve(weighted, Some(anchor), mode)
                .map_err(|e| diagnose(points.len(), e));
        }
    }
    let mut min_bits = u64::MAX;
    let mut peak = 0_f64;
    let mut peak_index = 0;
    let mut zero_count = 0;
    // 先处理两种符号的零。其余权重与 dense_range 使用相同的位序判定。
    // 短块内汇总零权重样本的有限性，出错时只需复核已处理的前缀。
    const BLOCK: usize = 128;
    for (block, chunk) in weights.chunks(BLOCK).enumerate() {
        let start = block * BLOCK;
        let mut invalid = false;
        for (j, &w) in chunk.iter().enumerate() {
            let i = start + j;
            if w == 0. {
                zero_count += 1;
                invalid |= check_sample(points[i], displacements[i], i).is_err();
            } else if w.to_bits() >= f64::INFINITY.to_bits() {
                return Err(diagnose(i + 1, Error::InvalidWeight { index: i }));
            } else {
                min_bits = min_bits.min(w.to_bits());
                if w > peak {
                    peak_index = i;
                    peak = w;
                }
            }
        }
        if invalid {
            return Err(diagnose(start + chunk.len(), Error::Degenerate));
        }
    }
    if peak == 0. {
        return Err(Error::Degenerate);
    }
    check_range(f64::from_bits(min_bits), peak)?;
    let anchor = (points[peak_index], displacements[peak_index], peak);
    let result = if zero_count == 0 {
        plan.solve(weighted, Some(anchor), mode)
    } else {
        // 大部分样本不参与求解时，分派开销可能超过有效计算量。
        let plan = if weights.len() - zero_count < Plan::MIN_PARALLEL {
            Plan::new(points.len(), NonZeroUsize::MIN)
        } else {
            plan
        };
        plan.solve(
            |r| weighted(r).filter(|&(_, _, w)| w > 0.),
            Some(anchor),
            mode,
        )
    };
    result.map_err(|e| diagnose(points.len(), e))
}

// 快速 Miri 缩短扫描块和测试输入，块尾仍位于开头 64 项检查之后。
const WEIGHT_BLOCK: usize = if cfg!(all(test, miri))
    && matches!(option_env!("YUKI_MIRI_SMALL"), Some(v) if matches!(v.as_bytes(), b"1"))
{
    128
} else {
    1024
};

// 小数组或开头已有零权重时，直接用逐项扫描，避免稀疏输入多读一遍。
// 正有限数的位序和数值顺序一致。负数、负零和非有限值的位模式都不小于正无穷。
// 块内只归约值。仅在最大值严格增大时记录块首下标，回查首个峰值至多读一块。
fn dense_range(weights: &[f64]) -> Option<(f64, f64, usize)> {
    if weights.len() < 64 || weights[..64].contains(&0.) {
        return None;
    }
    let (mut min, mut max, mut start) = (u64::MAX, 0_u64, 0);
    for (i, chunk) in weights.chunks(WEIGHT_BLOCK).enumerate() {
        let (lo, hi) = chunk.iter().fold((u64::MAX, 0_u64), |(lo, hi), w| {
            (lo.min(w.to_bits()), hi.max(w.to_bits()))
        });
        // 出现零或非法权重后，逐项扫描会按原顺序复核整组，无需继续读后续块。
        if lo == 0 || hi >= f64::INFINITY.to_bits() {
            return None;
        }
        min = min.min(lo);
        if hi > max {
            max = hi;
            start = i * WEIGHT_BLOCK;
        }
    }
    Some((f64::from_bits(min), f64::from_bits(max), start))
}

type Sample = (Vector, Vector, f64);

#[derive(Clone, Copy)]
struct Plan {
    len: usize,
    blocks: usize,
    workers: usize,
}

impl Plan {
    // 分开实例化两条路径，串行直接消费迭代器，让编译器把相邻的补偿累加向量化。
    #[inline(always)]
    fn solve<I: Iterator<Item = Sample> + Clone>(
        self,
        make: impl Fn(Range<usize>) -> I + Sync,
        anchor: Option<Sample>,
        mode: Mode,
    ) -> Result<Fit, Error> {
        let input = make(0..self.len);
        // 先抽查分散在输入各段的少量样本。薄片等容易相消的输入直接
        // 分两遍处理。抽查仅用于选路，最终判定使用全部有效样本。
        let fused = mode == Mode::Similarity && self.len >= 512 && {
            // 小批次缩短抽样，避免选路本身抵消省去第二次遍历的收益。
            let count = if self.len < 2048 { 12 } else { 32 };
            let stride = self.len / count;
            let probe = (0..count).flat_map(|i| {
                // 段内也错开位置，避免周期网格每次都采到同一行。
                let offset = (i as u32).wrapping_mul(0x9e37_79b9) as usize;
                let j = i * stride + offset % stride;
                make(j..j + 1)
            });
            anchor
                .or_else(|| input.clone().next())
                .is_some_and(|origin| suitable(probe, origin))
        };
        // 在进入归约前选定是否分组，避免串行小批量的判断进入并行工作闭包。
        match (self.blocks > 1, fused) {
            (false, true) if self.len < Self::COMPACT_END => {
                solve::<false, true, true, _>(input, self, make, anchor, mode)
            }
            (false, false) => solve::<false, false, false, _>(input, self, make, anchor, mode),
            (false, true) => solve::<false, true, false, _>(input, self, make, anchor, mode),
            (true, false) => solve::<true, false, true, _>(input, self, make, anchor, mode),
            (true, true) => solve::<true, true, true, _>(input, self, make, anchor, mode),
        }
    }

    const COMPACT_END: usize = 49_152;
    const MAX_BLOCKS: usize = 32;
    // 解释器下同步缩小分块和夹具，仍覆盖并行工作与不等长尾块。
    const BLOCK: usize = if cfg!(all(test, miri)) { 16 } else { 16_384 };
    const MIN_PARALLEL: usize = 3 * Self::BLOCK;

    fn new(len: usize, threads: NonZeroUsize) -> Self {
        let blocks = if threads.get() == 1 || len < Self::MIN_PARALLEL {
            1
        } else {
            // 大批次多留可领取的块，减少个别线程滞后造成的等待。
            let width = if len >= 8 * Self::BLOCK {
                Self::BLOCK / 2
            } else {
                Self::BLOCK
            };
            (len / width).min(Self::MAX_BLOCKS)
        };
        Self {
            len,
            blocks,
            workers: threads.get().min(blocks).min(8),
        }
    }

    // 块界只取决于输入长度。各线程写独立槽，归并顺序不随调度变化。
    fn reduce<T: Send + Default>(
        self,
        work: impl Fn(Range<usize>) -> T + Sync,
        merge: impl Fn(&mut T, T),
    ) -> T {
        self.reduce_with(work, merge, |_| true)
    }

    fn reduce_with<T: Send + Default>(
        self,
        work: impl Fn(Range<usize>) -> T + Sync,
        merge: impl Fn(&mut T, T),
        can_spawn: impl Fn(usize) -> bool,
    ) -> T {
        let mut slots: [T; Self::MAX_BLOCKS] = std::array::from_fn(|_| T::default());
        let width = self.len / self.blocks;
        dispatch(
            self.workers,
            slots[..self.blocks].iter_mut().enumerate(),
            |(i, slot)| {
                let end = if i + 1 == self.blocks {
                    self.len
                } else {
                    (i + 1) * width
                };
                *slot = work(i * width..end);
            },
            can_spawn,
        );
        let mut parts = slots.into_iter().take(self.blocks);
        let mut result = parts.next().unwrap_or_default();
        for part in parts {
            merge(&mut result, part);
        }
        result
    }
}

// 只在领取区间时加锁。工作线程迟到或启动失败时，其余线程仍能取完待处理块。
fn dispatch<T: Send>(
    workers: usize,
    jobs: impl Iterator<Item = T> + Send,
    work: impl Fn(T) + Sync,
    can_spawn: impl Fn(usize) -> bool,
) {
    let queue = std::sync::Mutex::new(jobs);
    let run = || loop {
        let next = queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .next();
        let Some(job) = next else { break };
        work(job);
    };
    std::thread::scope(|scope| {
        for i in 0..workers - 1 {
            if !can_spawn(i)
                || std::thread::Builder::new()
                    .spawn_scoped(scope, run)
                    .is_err()
            {
                break;
            }
        }
        run();
    });
}

#[derive(Default)]
struct Means {
    // 参考点偏移与位移偏移各分量的加权绝对值之和，仅用于判断相消。
    magnitude: [Vector; 2],
    total: Sum,
    count: usize,
    center: [Sum; 3],
    shift: [Sum; 3],
    sx: f64,
    sy: f64,
}

#[derive(Default)]
struct Moments {
    covariance: [[Sum; 3]; 3],
    spread: Sum,
    deformed_spread: Sum,
}

impl Moments {
    fn merge(&mut self, other: Self) {
        self.spread.merge(other.spread);
        self.deformed_spread.merge(other.deformed_spread);
        for (row, other) in self.covariance.iter_mut().zip(other.covariance) {
            for (entry, sum) in row.iter_mut().zip(other) {
                entry.merge(sum);
            }
        }
    }

    // 由锚点矩减去质心贡献。只在尺度适中、没有严重相消且三维支撑充足时使用。
    fn center(mut self, x: Vector, shift: Vector, weight: f64) -> Option<Self> {
        let y: Vector = std::array::from_fn(|i| x[i] + shift[i]);
        let xx = self.spread.value();
        let yy = self.deformed_spread.value();
        // 两侧平方和相差至多 16 倍，给后续三次乘积留出指数余量。
        if !(1e-60..=1e60).contains(&xx) || !(0.0625..=16.).contains(&(yy / xx)) {
            return None;
        }
        self.spread.add(-weight * dot(x, x));
        self.deformed_spread.add(-weight * dot(y, y));
        let a = self.spread.value();
        let b = self.deformed_spread.value();
        // 至少保留原平方和的八分之一，限制减法对舍入误差的放大。
        if a < xx / 8. || b < yy / 8. {
            return None;
        }
        for (row, yi) in self.covariance.iter_mut().zip(y) {
            for (entry, xi) in row.iter_mut().zip(x) {
                entry.add(-(weight * yi) * xi);
            }
        }
        // 行列式以两侧中心平方和的几何平均值归一化。小行列式包含薄片、
        // 近共线和低相关样本，这些情况交给原来的中心化归约和秩检查。
        let [r, s, t] = self.covariance.map(|row| row.map(Sum::value));
        let determinant = dot(r, rotation::cross(s, t));
        let norm = (a * b).sqrt();
        (determinant > (norm * norm * norm) / 2048.).then_some(self)
    }
}

#[derive(Default)]
struct MomentGroup {
    p: Vector,
    u: Vector,
    xx: f64,
    yy: f64,
    xy: [Vector; 3],
}

impl MomentGroup {
    #[inline(always)]
    fn flush(self, raw: &mut Moments, center: &mut [Sum; 3], shift: &mut [Sum; 3]) {
        for i in 0..3 {
            center[i].add_normalized(self.p[i]);
            shift[i].add_normalized(self.u[i]);
        }
        self.flush_moments(raw);
    }

    #[inline(always)]
    fn add_moments(&mut self, p: Vector, y: Vector, w: f64) {
        self.xx += w * dot(p, p);
        self.yy += w * dot(y, y);
        for (row, yi) in self.xy.iter_mut().zip(y) {
            for (entry, xi) in row.iter_mut().zip(p) {
                *entry += (w * yi) * xi;
            }
        }
    }

    #[inline(always)]
    fn flush_moments(self, raw: &mut Moments) {
        raw.spread.add_kahan(self.xx);
        raw.deformed_spread.add_kahan(self.yy);
        for (row, v) in raw.covariance.iter_mut().zip(self.xy) {
            for (entry, term) in row.iter_mut().zip(v) {
                entry.add_kahan(term);
            }
        }
    }
}

#[inline(always)]
fn means<const FUSED: bool, const BLOCKED: bool>(
    mut input: impl Iterator<Item = Sample>,
    offsets: impl Fn(Sample) -> Sample,
    equal: bool,
) -> (Means, Moments) {
    let mut raw = Moments::default();
    let mut total = Sum::default();
    let mut count = 0usize;
    let mut center = [Sum::default(); 3];
    let mut shift = [Sum::default(); 3];
    let (mut sx, mut sy) = (0_f64, 0_f64);
    // 分组锚点矩先求八项局部和，再补偿累加。尺度与相消检查仍针对整体。
    let mut magnitude = [[0.; 3]; 2];

    // 将整组补偿移出逐点循环。未分组和非融合路径仍逐项累加。
    let width = if FUSED && BLOCKED { 8 } else { 1 };
    'groups: loop {
        let mut group = MomentGroup::default();
        for i in 0..width {
            let Some(sample) = input.next() else {
                if FUSED && BLOCKED && i > 0 {
                    group.flush(&mut raw, &mut center, &mut shift);
                }
                break 'groups;
            };
            let (p, u, w) = offsets(sample);
            // 无权重锚点时每项权重均为 1，直接计数，避免重复做补偿加法。
            if equal {
                count += 1;
            } else {
                total.add_normalized(w);
            }
            for i in 0..3 {
                // 分组路径在归并后检查两侧幅值，若可能溢出会按串行顺序重算。
                if BLOCKED && FUSED {
                    let x = p[i] * w;
                    let d = u[i] * w;
                    group.p[i] += x;
                    group.u[i] += d;
                    magnitude[0][i] += x.abs();
                    magnitude[1][i] += d.abs();
                } else if BLOCKED {
                    center[i].add_normalized(p[i] * w);
                    shift[i].add_normalized(u[i] * w);
                } else {
                    center[i].add(p[i] * w);
                    shift[i].add(u[i] * w);
                }
            }
            if FUSED && BLOCKED {
                let y: Vector = std::array::from_fn(|i| p[i] + u[i]);
                group.add_moments(p, y, w);
            } else if FUSED {
                let y: Vector = std::array::from_fn(|i| p[i] + u[i]);
                raw.spread.add_kahan(w * dot(p, p));
                raw.deformed_spread.add_kahan(w * dot(y, y));
                for (row, yi) in raw.covariance.iter_mut().zip(y) {
                    for (entry, xi) in row.iter_mut().zip(p) {
                        entry.add_kahan((w * yi) * xi);
                    }
                }
            }
            // 两侧逐轴同步更新。NaN 不参与比较，样本错误由求解失败后的回查报告。
            for i in 0..3 {
                let x = p[i].abs();
                let y = (p[i] + u[i]).abs();
                if x > sx {
                    sx = x;
                }
                if y > sy {
                    sy = y;
                }
            }
        }
        if FUSED && BLOCKED {
            group.flush(&mut raw, &mut center, &mut shift);
        }
    }
    (
        Means {
            magnitude,
            total,
            count,
            center,
            shift,
            sx,
            sy,
        },
        raw,
    )
}
#[inline(always)]
fn moments<const GROUP: bool>(
    input: impl Iterator<Item = Sample>,
    offsets: impl Fn(Sample) -> Sample,
    center: Vector,
    shift: Vector,
    sx: f64,
    sy: f64,
) -> Moments {
    let normalized = input.map(offsets).map(|(p, u, w)| {
        let x = sub(p, center);
        let change = sub(u, shift);
        // 每个分量都进入平方和，非有限值由循环后的 bound 检查统一报告。
        // 按轴配对两侧的除法，保留各自的尺度与舍入顺序。
        let pairs: [[f64; 2]; 3] = std::array::from_fn(|i| [x[i] / sx, (x[i] + change[i]) / sy]);
        let x = pairs.map(|v| v[0]);
        let y = pairs.map(|v| v[1]);
        (x, y, w)
    });
    let mut raw = Moments::default();
    if GROUP {
        let mut items = normalized;
        loop {
            let mut group = MomentGroup::default();
            for i in 0..8 {
                let Some((p, y, w)) = items.next() else {
                    if i > 0 {
                        group.flush_moments(&mut raw);
                    }
                    return raw;
                };
                group.add_moments(p, y, w);
            }
            group.flush_moments(&mut raw);
        }
    }
    for (x, y, w) in normalized {
        raw.spread.add_normalized(w * dot(x, x));
        raw.deformed_spread.add_normalized(w * dot(y, y));
        for (row, y) in raw.covariance.iter_mut().zip(y) {
            for (entry, x) in row.iter_mut().zip(x) {
                entry.add_normalized((w * y) * x);
            }
        }
    }
    raw
}

fn suitable(input: impl Iterator<Item = Sample>, (p, u, w): Sample) -> bool {
    let (mean, raw) = means::<true, false>(input, |(x, d, v)| (sub(x, p), sub(d, u), v / w), false);
    let total = mean.total.value();
    if total <= 0. {
        return false;
    }
    let center = mean.center.map(|s| s.value() / total);
    let shift = mean.shift.map(|s| s.value() / total);
    raw.center(center, shift, total).is_some()
}

// 只重算发生相消的一侧或两侧。两侧共用一次分块读取，各分量仍独立补偿。
fn corrected_sums<const N: usize, I: Iterator<Item = Sample>>(
    plan: Plan,
    samples: impl Fn(Range<usize>) -> I + Sync,
    select: impl Fn(Vector, Vector) -> [Vector; N] + Sync,
) -> [[Sum; 3]; N]
where
    [[Sum; 3]; N]: Default,
{
    plan.reduce(
        |r| {
            let mut sums = [[Sum::default(); 3]; N];
            for (p, u, w) in samples(r) {
                for (v, terms) in sums.iter_mut().zip(select(p, u)) {
                    for (sum, term) in v.iter_mut().zip(terms) {
                        sum.add_normalized(term * w);
                    }
                }
            }
            sums
        },
        |a, b| {
            for (x, y) in a.iter_mut().flatten().zip(b.into_iter().flatten()) {
                x.merge(y);
            }
        },
    )
}

fn solve<
    const PARALLEL: bool,
    const FUSED: bool,
    const BLOCKED: bool,
    I: Iterator<Item = Sample> + Clone,
>(
    input: I,
    plan: Plan,
    samples: impl Fn(Range<usize>) -> I + Sync,
    weighted_anchor: Option<Sample>,
    mode: Mode,
) -> Result<Fit, Error> {
    // 先平移到最大权重点附近，分别对参考坐标与位移求均值。
    let (anchor, anchor_shift, max_weight) = weighted_anchor
        .or_else(|| input.clone().next())
        .ok_or(Error::Degenerate)?;
    let offsets = |(p, u, w): Sample| (sub(p, anchor), sub(u, anchor_shift), w / max_weight);
    // 小批量复用分组补偿，不派发线程。大批量串行计算保留逐项顺序。
    let compact =
        !PARALLEL && mode == Mode::Similarity && (64..Plan::COMPACT_END).contains(&plan.len);
    let grouped = FUSED && BLOCKED;
    let collect = |items: I| means::<FUSED, BLOCKED>(items, offsets, weighted_anchor.is_none());
    let (
        Means {
            magnitude,
            total,
            count,
            center,
            shift,
            sx,
            sy,
        },
        raw,
    ) = if !PARALLEL {
        collect(input.clone())
    } else {
        plan.reduce(
            |range| collect(samples(range)),
            |(a, raw), (b, other)| {
                if FUSED {
                    raw.merge(other);
                }
                a.total.merge(b.total);
                a.count += b.count;
                for i in 0..3 {
                    a.magnitude[0][i] += b.magnitude[0][i];
                    a.magnitude[1][i] += b.magnitude[1][i];
                    a.center[i].merge(b.center[i]);
                    a.shift[i].merge(b.shift[i]);
                }
                a.sx = a.sx.max(b.sx);
                a.sy = a.sy.max(b.sy);
            },
        )
    };
    // |u| 至多为 |p| 与 |p+u| 之和。若块内或跨块累加可能溢出，
    // 沿用原输入顺序，以免相反符号抵消的位置改变求解结果。
    if (grouped || PARALLEL) && sx.max(sy) > f64::MAX / (4. * plan.len as f64) {
        return solve::<false, false, false, _>(input, plan, samples, weighted_anchor, mode);
    }
    if !sx.is_finite() || !sy.is_finite() {
        return Err(Error::NumericRange);
    }
    if sx == 0. || sy == 0. {
        return Err(Error::Degenerate);
    }
    let total = if weighted_anchor.is_none() {
        count as f64
    } else {
        total.value()
    };
    let mean = |s: Sum| s.value() / total;
    // 短组内的舍入误差会在正负项抵消时放大。任一轴保留不足
    // 绝对值和的 1/64 时，仅按原块序逐项补偿重算对应的三维均值。
    let cancelled = |sums: [Sum; 3], abs: Vector| {
        grouped && !(0..3).all(|i| sums[i].value().abs() * 64. >= abs[i])
    };
    let relative = |r| samples(r).map(offsets);
    let [center, shift] = match (
        cancelled(center, magnitude[0]),
        cancelled(shift, magnitude[1]),
    ) {
        (false, false) => [center, shift],
        (true, false) => [corrected_sums(plan, relative, |p, _| [p])[0], shift],
        (false, true) => [center, corrected_sums(plan, relative, |_, u| [u])[0]],
        (true, true) => corrected_sums(plan, relative, |p, u| [p, u]),
    };
    let center = finite(center.map(mean))?;
    let shift = finite(shift.map(mean))?;
    let centered = if FUSED && sx.max(sy) <= 1e60 {
        raw.center(center, shift, total)
    } else {
        None
    };
    let (moments, ratio) = if let Some(result) = centered {
        (result, 1.)
    } else {
        // 抽样充分而整体支撑不足时，恢复逐项均值后再计算中心矩。
        if grouped && !PARALLEL {
            return solve::<false, false, false, _>(input, plan, samples, weighted_anchor, mode);
        }
        let result = if PARALLEL {
            plan.reduce(
                |range| moments::<false>(samples(range), offsets, center, shift, sx, sy),
                Moments::merge,
            )
        } else {
            let accurate = || moments::<false>(input.clone(), offsets, center, shift, sx, sy);
            // 还原尺度时要乘 sy/sx，极端尺度下沿用逐项补偿，避免末位差异跨过溢出边界。
            if compact && [sx, sy].iter().all(|x| (1e-60..=1e60).contains(x)) {
                let fast = moments::<true>(input.clone(), offsets, center, shift, sx, sy);
                // 已经逐点中心化，无须再减质心贡献。以归一化行列式排除
                // 近奇异、镜像和低相关数据，阈值与最终秩判定分开。
                let [a, b, c] = fast.covariance.map(|row| row.map(Sum::value));
                let norm = fast.spread.value().sqrt() * fast.deformed_spread.value().sqrt();
                if norm > 1e-60 && dot(a, rotation::cross(b, c)) > norm * norm * norm / 1_048_576. {
                    fast
                } else {
                    accurate()
                }
            } else {
                accurate()
            }
        };
        (result, sy / sx)
    };
    let Moments {
        covariance,
        spread,
        deformed_spread,
    } = moments;
    let covariance = covariance.map(|row| row.map(Sum::value));
    let spread = spread.value();
    // 两侧都有空间跨度时，互协方差仍可能完全抵消。避免把舍入误差放大为旋转。
    let magnitude = covariance.into_iter().map(max_abs).fold(0., f64::max);
    let bound = spread.sqrt() * deformed_spread.value().sqrt();
    if !bound.is_normal() || !magnitude.is_finite() {
        return Err(Error::NumericRange);
    }
    if magnitude <= 16. * f64::EPSILON * bound {
        return Err(Error::Degenerate);
    }
    let rotation = rotation::solve(covariance, magnitude, mode)?;
    let scale = match mode {
        Mode::Rigid => 1.,
        Mode::Similarity => {
            let projection: f64 = rotation
                .into_iter()
                .zip(covariance)
                .map(|(r, c)| dot(r, c))
                .sum();
            let scale = (projection / spread) * ratio;
            if !scale.is_finite() || scale <= 0. {
                return Err(Error::NumericRange);
            }
            scale
        }
    };
    let mut correction = rotation.map(|row| row.map(|v| v * scale));
    for (i, row) in correction.iter_mut().enumerate() {
        row[i] -= 1.;
    }
    Ok(Fit {
        correction,
        rotation,
        scale,
        anchor,
        anchor_shift,
        center,
        shift,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // 允许三阶矩阵正交化及回代累积的舍入误差。
    fn close(actual: Vector, expected: Vector) {
        assert!(
            max_abs(sub(actual, expected)) < 1e-12,
            "{actual:?} vs {expected:?}"
        );
    }

    #[test]
    fn unfinished_blocks_are_recovered_in_order() {
        let plan = Plan {
            len: 13,
            blocks: 4,
            workers: 3,
        };
        for limit in [0, 1, 2] {
            let indices = plan.reduce_with(
                |r| r.collect::<Vec<_>>(),
                |out, part| out.extend(part),
                |worker| worker < limit,
            );
            assert_eq!(indices, (0..13).collect::<Vec<_>>());
        }
    }

    // 两次独立正交化的末位可能不同。块序另用整数区间精确检查。
    fn close_motion(a: Fit, b: Fit) {
        for (left, right) in a.rotation().into_iter().zip(b.rotation()) {
            close(left, right);
        }
        assert!((a.scale() - b.scale()).abs() < 1e-12);
    }

    #[test]
    fn anchored_and_two_pass_solutions_agree_on_weighted_motion() -> Result<(), Error> {
        // 先绕 z 轴旋转，再放大 1.5 倍，叠加局部挠曲。第一项权重最大。
        let data: [Sample; 32] = std::array::from_fn(|i| {
            let p: Vector = std::array::from_fn(|j| if i & (1 << j) == 0 { -1. } else { 1. });
            let [x, y, z] = p;
            (
                p,
                [3. - 1.5 * y - x, 1.5 * x - y, 0.5 * z + x * y / 32.],
                (7 - i % 7) as f64,
            )
        });
        assert!(suitable(data.into_iter(), data[0]));
        let plan = Plan::new(data.len(), NonZeroUsize::MIN);
        let range = |r: Range<usize>| data[r].iter().copied();
        let anchor = Some(data[0]);
        let fast = solve::<false, true, false, _>(
            range(0..data.len()),
            plan,
            range,
            anchor,
            Mode::Similarity,
        )?;
        let full = solve::<false, false, false, _>(
            range(0..data.len()),
            plan,
            range,
            anchor,
            Mode::Similarity,
        )?;
        close_motion(fast, full);
        for (p, u, _) in data {
            close(
                fast.residual(p, u, Frame::Deformed)?,
                full.residual(p, u, Frame::Deformed)?,
            );
        }
        Ok(())
    }

    #[test]
    fn small_similarity_keeps_sparse_support_and_tail_errors() -> Result<(), Error> {
        let cube: Vec<Vector> = (0..512)
            .map(|i| std::array::from_fn(|j| if i & (1 << j) == 0 { -1. } else { 1. }))
            .collect();
        let dilation: Vec<_> = cube.iter().map(|p| p.map(|x| x * 0.25)).collect();
        let fit_cube = fit(&cube, &dilation, None, Mode::Similarity)?;
        assert!((fit_cube.scale() - 1.25).abs() < 1e-12);

        // 抽样未覆盖末尾的支撑点时仍须完整求解，零权重也要检查样本。
        let mut points = vec![[0.; 3]; 513];
        let mut weights = vec![0.; points.len()];
        for (i, p) in points[505..].iter_mut().enumerate() {
            *p = std::array::from_fn(|j| if i & (1 << j) == 0 { -1. } else { 1. });
        }
        weights[505..].fill(1.);
        let shifts: Vec<_> = points.iter().map(|p| p.map(|x| x * 0.25)).collect();
        let solve = |p: &[Vector]| fit(p, &shifts, Some(&weights), Mode::Similarity);
        assert!((solve(&points)?.scale() - 1.25).abs() < 1e-12);
        points[504][1] = f64::NAN;
        assert_eq!(
            solve(&points).err(),
            Some(Error::InvalidSample { index: 504 })
        );
        Ok(())
    }

    #[test]
    fn compact_extreme_scale_preserves_finite_solution() -> Result<(), Error> {
        // 分组求和的末位差异可能使最大有限尺度还原时溢出。
        let mut points = [[0.; 3]; 64];
        for (axis, value) in [1., 0.30, 0.36].into_iter().enumerate() {
            points[2 * axis + 1][axis] = value;
            points[2 * axis + 2][axis] = -value;
        }
        let shifts = points.map(|p| p.map(|x| x * f64::MAX));
        assert_eq!(
            fit(&points, &shifts, None, Mode::Similarity)?.scale(),
            f64::MAX
        );
        Ok(())
    }

    #[test]
    fn compact_centered_groups_preserve_tails_rank_and_orientation() -> Result<(), Error> {
        // 三轴尺度不同，权重不等。逐项二阶矩作为尾组对照。
        let data: [Sample; 71] = std::array::from_fn(|i| {
            let p = [(i % 5) as f64, (i % 7) as f64, (i % 11) as f64 / 16.];
            (
                p,
                [p[2] / 16., -p[0] / 8., p[1] / 4.],
                (8 - i % 8) as f64 / 8.,
            )
        });
        let points = data.map(|(p, _, _)| p);
        for len in 63..=71 {
            let items = data[..len].iter().copied();
            let center = [2., 3., 0.25];
            let shift = [0.01, -0.25, 0.75];
            let grouped = moments::<true>(items.clone(), |s| s, center, shift, 6., 7.);
            let full = moments::<false>(items, |s| s, center, shift, 6., 7.);
            for (a, b) in grouped.covariance.into_iter().zip(full.covariance) {
                close(a.map(Sum::value), b.map(Sum::value));
            }
            assert!((grouped.spread.value() - full.spread.value()).abs() < 1e-12);
            assert!((grouped.deformed_spread.value() - full.deformed_spread.value()).abs() < 1e-12);
        }
        let flat = points.map(|[x, y, _]| [x, y, 0.]);
        assert_eq!(
            fit(&flat, &[[0.; 3]; 71], None, Mode::Similarity).err(),
            Some(Error::Degenerate)
        );
        let reflected = points.map(|[x, _, _]| [-2. * x, 0., 0.]);
        assert_eq!(
            fit(&points, &reflected, None, Mode::Similarity).err(),
            Some(Error::Reflection)
        );
        Ok(())
    }

    #[test]
    fn parallel_groups_include_each_partial_tail() -> Result<(), Error> {
        // 短块覆盖所有不足八项的尾组，非等权样本使遗漏最后一项可观测。
        let data: [Sample; 46] = std::array::from_fn(|i| {
            let p = [5, 7, 11].map(|d| (i % d) as f64);
            (p, [p[2] / 16., -p[0] / 8., p[1] / 4.], (8 - i % 8) as f64)
        });
        for len in (32..=46).step_by(2) {
            let range = |r: Range<usize>| data[r].iter().copied();
            let plan = Plan {
                len,
                blocks: 2,
                workers: 2,
            };
            let anchor = Some(data[0]);
            let batch =
                solve::<true, true, true, _>(range(0..len), plan, range, anchor, Mode::Similarity)?;
            let full = solve::<false, false, false, _>(
                range(0..len),
                plan,
                range,
                anchor,
                Mode::Similarity,
            )?;
            close_motion(batch, full);
        }
        let split = 8 * Plan::BLOCK;
        assert_eq!(Plan::new(split - 1, NonZeroUsize::MAX).blocks, 7);
        assert_eq!(Plan::new(split, NonZeroUsize::MAX).blocks, 16);
        let plan = Plan::new(16 * Plan::BLOCK, NonZeroUsize::MAX);
        assert_eq!((plan.blocks, plan.workers), (32, 8));
        Ok(())
    }

    #[test]
    fn grouped_means_recover_terms_lost_to_cancellation() -> Result<(), Error> {
        use std::sync::atomic::{AtomicUsize, Ordering};

        // 每块中间的小量会被普通加法舍去。参考点与位移在不同轴上相消。
        let tiny = f64::EPSILON / 4.;
        for (point, displacement) in [(true, true), (true, false), (false, true), (false, false)] {
            let data: [Sample; 16] = std::array::from_fn(|i| {
                let j = i % 8;
                let x = [0., 1., tiny, -1., 0., 0., 0., 0.][j];
                let p = [
                    if point { x } else { x.abs() },
                    (j % 3) as f64,
                    (j / 4) as f64,
                ];
                let d = if displacement { x } else { x.abs() };
                (p, [0., d / 8., 0.], if j == 2 { 0.5 } else { 1. })
            });
            let reads = [AtomicUsize::new(0), AtomicUsize::new(0)];
            let range = |r: Range<usize>| {
                reads[r.start / 8].fetch_add(1, Ordering::Relaxed);
                data[r].iter().copied()
            };
            let plan = Plan {
                len: data.len(),
                blocks: 2,
                workers: 2,
            };
            let fit = solve::<true, true, true, _>(
                data.iter().copied(),
                plan,
                range,
                Some(data[0]),
                Mode::Similarity,
            )?;
            // 每块先求锚点矩，任一侧相消时只再读取一次。
            assert_eq!(
                reads.map(AtomicUsize::into_inner),
                [1 + usize::from(point || displacement); 2]
            );
            assert_eq!(fit.center[0], if point { tiny / 15. } else { 4. / 15. });
            assert_eq!(
                fit.shift[1],
                if displacement { tiny / 120. } else { 0.5 / 15. }
            );
        }
        Ok(())
    }

    #[test]
    fn anchored_moments_require_well_resolved_centered_data() -> Result<(), Error> {
        let cube: [Sample; 8] = std::array::from_fn(|i| {
            let p = std::array::from_fn(|axis| if i & (1 << axis) == 0 { 0. } else { 2. });
            (p, [0.; 3], 1.)
        });
        assert!(suitable(cube.into_iter(), cube[0]));
        for factor in [0., 1e-5, 1e-90, 1e90] {
            let thin = cube.map(|([x, y, z], u, w)| ([x, y, z * factor], u, w));
            assert!(!suitable(thin.into_iter(), thin[0]));
        }
        // 锚点离点群很远，平移后不能从原始二阶矩相减。
        assert!(!suitable(cube.into_iter(), ([1e12; 3], [0.; 3], 1.)));
        let plan = Plan::new(cube.len(), NonZeroUsize::MIN);
        let run = |data: &[Sample; 8]| {
            let range = |r: Range<usize>| data[r].iter().copied();
            solve::<false, true, false, _>(range(0..8), plan, range, None, Mode::Similarity)
        };
        let far = cube.map(|([x, y, z], u, w)| ([x + 1e12, y, z], u, w));
        let motion = run(&far)?;
        close(
            motion.residual(far[5].0, [0.; 3], Frame::Deformed)?,
            [0.; 3],
        );
        let flat = cube.map(|([x, y, _], u, w)| ([x, y, 0.], u, w));
        assert_eq!(run(&flat).err(), Some(Error::Degenerate));
        Ok(())
    }

    #[test]
    fn block_cancellation_preserves_serial_overflow() -> Result<(), Error> {
        let n = Plan::BLOCK * 3;
        let mut p = vec![[0.; 3]; n];
        let u = vec![[0.; 3]; n];
        let a = 0.75 * f64::MAX;
        p[2][1] = a;
        p[3][2] = a;
        p[Plan::BLOCK][0] = a;
        let solve =
            |p: &[Vector]| fit_with_threads(p, &u, None, Mode::Similarity, NonZeroUsize::MAX);
        p[1][0] = -a;
        p[Plan::BLOCK + 1][0] = a;
        close_motion(solve(&p)?, fit(&p, &u, None, Mode::Similarity)?);
        p[1][0] = a;
        p[Plan::BLOCK + 1][0] = -a;
        assert_eq!(
            fit(&p, &u, None, Mode::Similarity).err(),
            Some(Error::NumericRange)
        );
        assert_eq!(solve(&p).err(), Some(Error::NumericRange));
        Ok(())
    }

    #[test]
    fn parallel_moments_keep_block_order_and_sample_indices() -> Result<(), Error> {
        let n = Plan::BLOCK * 4 + 3;
        let p: Vec<_> = (0..n)
            .map(|i| [37, 23, 7].map(|m| (i % m) as f64))
            .collect();
        let mut u: Vec<_> = p
            .iter()
            .map(|&[x, y, z]| {
                [
                    1. - x - 1.2 * y,
                    1.2 * x - y + 0.00001 * x * z,
                    0.2 * z + 3.,
                ]
            })
            .collect();
        let mut w: Vec<_> = (0..n).map(|i| (i % 17) as f64).collect();
        let budget = |k| NonZeroUsize::new(k).unwrap_or(NonZeroUsize::MIN);
        let solve = |u: &[Vector], w: Option<&[f64]>, k| {
            fit_with_threads(&p, u, w, Mode::Similarity, budget(k))
        };
        let serial = fit(&p, &u, Some(&w), Mode::Similarity)?;
        let two = solve(&u, Some(&w), 2)?;
        let many = solve(&u, Some(&w), usize::MAX)?;
        close_motion(two, many);
        let batch = two.residuals(&p, &u, Frame::Deformed)?;
        for ((&x, &v), r) in p.iter().zip(&u).zip(batch) {
            close(r, serial.residual(x, v, Frame::Deformed)?);
            close(r, many.residual(x, v, Frame::Deformed)?);
            assert_eq!(
                r.map(f64::to_bits),
                two.residual(x, v, Frame::Deformed)?.map(f64::to_bits)
            );
        }
        w.fill(1.);
        let implicit = solve(&u, None, 3)?;
        let explicit = solve(&u, Some(&w), 2)?;
        close_motion(implicit, explicit);
        let index = 2 * Plan::BLOCK + 1;
        u[index][1] = f64::NAN;
        assert_eq!(
            solve(&u, Some(&w), 3).err(),
            Some(Error::InvalidSample { index })
        );
        w[index] = 0.;
        w[n - 1] = -1.;
        assert_eq!(
            solve(&u, Some(&w), 3).err(),
            Some(Error::InvalidSample { index })
        );
        Ok(())
    }

    #[test]
    fn residual_frames_preserve_local_bending() -> Result<(), Error> {
        // 立方体绕 z 轴转 90°、放大两倍后叠加与线性运动正交的局部位移。
        let points: [Vector; 8] =
            std::array::from_fn(|i| [1, 2, 4].map(|mask| if i & mask == 0 { -1. } else { 1. }));
        let shifts =
            points.map(|[x, y, z]| [-2. * y + 3. - x, 2. * x + 0.125 * x * y - 2. - y, z + 4.]);
        let motion = fit(&points, &shifts, None, Mode::Similarity)?;
        assert!((motion.scale() - 2.).abs() < 1e-12);
        for (p, u) in points.into_iter().zip(shifts) {
            let bend = 0.125 * p[0] * p[1];
            close(motion.residual(p, u, Frame::Deformed)?, [0., bend, 0.]);
            close(motion.residual(p, u, Frame::Reference)?, [bend, 0., 0.]);
        }
        Ok(())
    }

    #[test]
    fn weighted_bending_is_orthogonal_on_each_layer() -> Result<(), Error> {
        // 每层四点权重相同，xy 与常量和三个坐标分别正交。两层权重不同，
        // 再加一个零权重观测点，其位移不影响解，但仍能计算该点的残差。
        let points: [Vector; 9] = std::array::from_fn(|i| {
            if i == 8 {
                [0.; 3]
            } else {
                [1, 2, 4].map(|mask| if i & mask == 0 { -1. } else { 1. })
            }
        });
        let weights = [1., 1., 1., 1., 3., 3., 3., 3., 0.];
        let mut shifts =
            points.map(|[x, y, z]| [3. - 2. * y - x, 2. * x - y - 2. + 0.125 * x * y, z + 4.]);
        shifts[8] = [3., 6., 4.];
        let motion = fit(&points, &shifts, Some(&weights), Mode::Similarity)?;
        assert!((motion.scale() - 2.).abs() < 1e-12);
        for frame in [Frame::Reference, Frame::Deformed] {
            let batch = motion.residuals(&points, &shifts, frame)?;
            assert_eq!(batch.len(), points.len());
            for (i, v) in batch.into_iter().enumerate() {
                let expected = motion.residual(points[i], shifts[i], frame)?;
                assert_eq!(v.map(f64::to_bits), expected.map(f64::to_bits));
            }
        }
        for (point, shift) in points.into_iter().zip(shifts) {
            let bend = if point == [0.; 3] {
                8.
            } else {
                0.125 * point[0] * point[1]
            };
            close(
                motion.residual(point, shift, Frame::Reference)?,
                [bend, 0., 0.],
            );
            close(
                motion.residual(point, shift, Frame::Deformed)?,
                [0., bend, 0.],
            );
        }
        Ok(())
    }

    #[test]
    fn weighted_validation_preserves_first_error_before_solving() {
        let mut points = [[0.; 3]; 3];
        points[1][2] = f64::NAN;
        let error =
            |weights: [f64; 3]| fit(&points, &[[0.; 3]; 3], Some(&weights), Mode::Similarity).err();
        assert_eq!(
            error([-1., 0., 1.]),
            Some(Error::InvalidWeight { index: 0 })
        );
        for weights in [[0.; 3], [1., -1., 2.], [1., 0., -1.]] {
            assert_eq!(error(weights), Some(Error::InvalidSample { index: 1 }));
        }
    }

    #[test]
    fn zero_weight_errors_across_block_boundaries_keep_the_first_index() {
        for index in [127, 128, 129] {
            let mut weights = [1.; 132];
            weights[index] = -0.;
            weights[index + 1] = -1.;
            let mut points = [[0.; 3]; 132];
            points[index][0] = f64::NAN;
            assert_eq!(
                fit(&points, &[[0.; 3]; 132], Some(&weights), Mode::Rigid).err(),
                Some(Error::InvalidSample { index })
            );
        }
    }

    #[test]
    fn invalid_positive_sample_precedes_later_weight_and_range_errors() {
        let mut points = [[0.; 3]; 4];
        let mut shifts = [[0.; 3]; 4];
        shifts[1][0] = f64::INFINITY;
        points[3][1] = f64::NAN;
        for weights in [
            [1.; 4],
            [1., 1., -1., 0.],
            [1., 1., 1., 0.],
            [f64::MIN_POSITIVE, 1., f64::MAX, 1.],
        ] {
            assert_eq!(
                fit(&points, &shifts, Some(&weights), Mode::Rigid).err(),
                Some(Error::InvalidSample { index: 1 })
            );
        }
    }

    #[test]
    fn weighted_oblique_motion_is_unit_independent() -> Result<(), Error> {
        for unit in [1e-150, 1., 1e150] {
            let points = [
                [0., 0., 0.],
                [1., 0., 0.],
                [0., 2., 0.],
                [0., 0., 3.],
                [2., 1., 4.],
                [0.; 3],
            ]
            .map(|p| p.map(|x| x * unit));
            let mut shifts =
                points.map(|[x, y, z]| [z - x, 0.6 * x - 1.8 * y, 0.8 * x + 0.6 * y - z]);
            // 两次原点观测的加权平均为零，下标 4 未参与拟合。
            shifts[0][0] = 3. * unit;
            shifts[5][0] = -unit;
            let weights = [1., 2., 5., 6., 0., 3.].map(|w| w * 1e307);
            shifts[4] = [f64::MAX; 3];
            let motion = fit(&points, &shifts, Some(&weights), Mode::Similarity)?;
            assert!((motion.scale() - 1.).abs() < 1e-12);
            for (row, want) in
                motion
                    .rotation()
                    .into_iter()
                    .zip([[0., 0., 1.], [0.6, -0.8, 0.], [0.8, 0.6, 0.]])
            {
                close(row, want);
            }
        }
        Ok(())
    }

    #[test]
    fn rigid_plane_keeps_expansion_far_from_origin() -> Result<(), Error> {
        let local = [[1., 1., 0.], [-1., 1., 0.], [-1., -1., 0.], [1., -1., 0.]];
        let points = local.map(|p| p.map(|v| v + 1e15));
        let shifts = local.map(|p| p.map(|v| v * 0.001 + 3.));
        let motion = fit(&points, &shifts, None, Mode::Rigid)?;
        assert_eq!(motion.scale(), 1.);
        close(
            motion.residual(points[0], shifts[0], Frame::Reference)?,
            [0.001, 0.001, 0.],
        );
        assert_eq!(
            fit(&points, &shifts, None, Mode::Similarity).err(),
            Some(Error::Degenerate)
        );
        assert_eq!(
            motion.residual([f64::NAN; 3], [0.; 3], Frame::Reference),
            Err(Error::InvalidSample { index: 0 })
        );
        Ok(())
    }

    #[test]
    fn uncorrelated_point_sets_have_no_resolvable_rotation() {
        // 各轴变形后坐标为 [7, -8, 1]，均值和与原坐标的内积均为零。
        let indices: [[usize; 3]; 27] = std::array::from_fn(|i| [i / 9, i / 3 % 3, i % 3]);
        let points = indices.map(|p| p.map(|i| [0., 1., 8.][i]));
        let shifts = indices.map(|p| p.map(|i| [7., -9., -7.][i]));
        for mode in [Mode::Rigid, Mode::Similarity] {
            assert_eq!(
                fit(&points, &shifts, None, mode).err(),
                Some(Error::Degenerate)
            );
        }
    }

    #[test]
    fn batch_residuals_report_the_first_failed_observation() -> Result<(), Error> {
        let p = [[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let u = p.map(|[x, y, z]| [y, -x, z]);
        let motion = fit(&p, &u, None, Mode::Similarity)?;
        for frame in [Frame::Reference, Frame::Deformed] {
            assert!(motion.residuals(&[], &[], frame)?.is_empty());
            assert_eq!(
                motion.residuals(&p, &u[..3], frame),
                Err(Error::LengthMismatch)
            );
            let mut points = [p[0], p[1], [f64::MAX; 3]];
            let mut shifts = [u[0], [f64::INFINITY; 3], [-f64::MAX; 3]];
            assert_eq!(
                motion.residuals(&points, &shifts, frame),
                Err(Error::InvalidSample { index: 1 })
            );
            points.swap(1, 2);
            shifts.swap(1, 2);
            assert_eq!(
                motion.residuals(&points, &shifts, frame),
                Err(Error::NumericRange)
            );
            points[1] = [f64::NAN; 3];
            assert_eq!(
                motion.residuals(&points, &shifts, frame),
                Err(Error::InvalidSample { index: 1 })
            );
        }
        Ok(())
    }

    #[test]
    fn implicit_weights_match_explicit_ones_and_keep_error_indices() -> Result<(), Error> {
        let p = [[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let mut u = p.map(|[x, y, z]| [y, -x, z]);
        let equal = fit(&p, &u, None, Mode::Similarity)?;
        let explicit = fit(&p, &u, Some(&[1.; 4]), Mode::Similarity)?;
        for (row, expected) in equal.rotation().into_iter().zip(explicit.rotation()) {
            close(row, expected);
        }
        assert!((equal.scale() - explicit.scale()).abs() < 1e-12);
        for frame in [Frame::Reference, Frame::Deformed] {
            assert_eq!(
                equal.residual(p[1], [0., f64::INFINITY, 0.], frame),
                Err(Error::InvalidSample { index: 0 })
            );
            assert_eq!(
                equal.residual([f64::MAX; 3], [-f64::MAX; 3], frame),
                Err(Error::NumericRange)
            );
        }
        u[2][1] = f64::NAN;
        assert_eq!(
            fit(&p, &u, None, Mode::Rigid).err(),
            Some(Error::InvalidSample { index: 2 })
        );
        assert_eq!(
            fit(&[], &[], None, Mode::Rigid).err(),
            Some(Error::Degenerate)
        );
        Ok(())
    }

    #[test]
    fn dense_weights_keep_first_peak_and_late_errors() -> Result<(), Error> {
        let points: [Vector; 72] = std::array::from_fn(|i| [2, 3, 5].map(|m| (i % m) as f64));
        let mut u = points.map(|[x, y, z]| [x + 1., y - 1., z]);
        let mut weights = [f64::from_bits(1); 72];
        for n in [63, 64, 72] {
            let equal = fit(&points[..n], &u[..n], None, Mode::Similarity)?;
            let explicit = fit(&points[..n], &u[..n], Some(&weights[..n]), Mode::Similarity)?;
            assert_eq!(equal.center, explicit.center);
            assert_eq!(equal.shift, explicit.shift);
            // 位移对应两倍缩放和固定平移。正交迭代允许末位舍入差异。
            for motion in [equal, explicit] {
                assert!((motion.scale() - 2.).abs() < 1e-12);
                for (i, row) in motion.rotation().into_iter().enumerate() {
                    let mut axis = [0.; 3];
                    axis[i] = 1.;
                    close(row, axis);
                }
            }
        }
        weights.fill(1.);
        weights[65] = 2.;
        weights[68] = 2.;
        let motion = fit(&points, &u, Some(&weights), Mode::Similarity)?;
        assert_eq!(motion.anchor, points[65]);
        for bad in [-1., f64::INFINITY, f64::NAN] {
            weights[70] = bad;
            assert_eq!(
                fit(&points, &u, Some(&weights), Mode::Rigid).err(),
                Some(Error::InvalidWeight { index: 70 })
            );
        }
        u[67][0] = f64::NAN;
        for tail in [-0., 0., 1., -1.] {
            weights[70] = tail;
            assert_eq!(
                fit(&points, &u, Some(&weights), Mode::Rigid).err(),
                Some(Error::InvalidSample { index: 67 })
            );
        }
        Ok(())
    }

    #[test]
    fn dense_peak_preserves_ties_across_blocks() -> Result<(), Error> {
        let boundary = 2 * WEIGHT_BLOCK;
        let points: Vec<Vector> = (0..boundary + 3)
            .map(|i| [i as f64, (i % 5) as f64, (i % 7) as f64])
            .collect();
        let shifts = vec![[0.; 3]; points.len()];
        let mut weights = vec![1.; points.len()];
        weights[boundary - 1] = 2.;
        weights[boundary] = 2.;
        let solve = |w: &[f64]| fit(&points, &shifts, Some(w), Mode::Rigid);
        assert_eq!(solve(&weights)?.anchor, points[boundary - 1]);
        weights[boundary + 2] = 3.;
        assert_eq!(solve(&weights)?.anchor, points[boundary + 2]);
        // 首块末尾出现零时，回退仍需查到后续块的首个峰值和非法权重。
        weights[boundary + 2] = 1.;
        for boundary_weight in [1., 0., -0.] {
            weights[WEIGHT_BLOCK - 1] = boundary_weight;
            assert_eq!(solve(&weights)?.anchor, points[boundary - 1]);
            weights[boundary + 1] = f64::NAN;
            assert_eq!(
                solve(&weights).err(),
                Some(Error::InvalidWeight {
                    index: boundary + 1
                })
            );
            weights[boundary + 1] = 1.;
        }
        Ok(())
    }

    #[test]
    fn smallest_positive_weight_controls_range_after_input_validation() -> Result<(), Error> {
        let p: [Vector; 72] = std::array::from_fn(|i| [2, 3, 5].map(|m| (i % m) as f64));
        for n in [63, 64, 72] {
            for first in [1., 0., -0.] {
                let mut w = [1.; 72];
                w[0] = first;
                w[2] = 2.;
                w[4] = 2. * f64::MIN_POSITIVE;
                let mut u = [[0.; 3]; 72];
                let solve = |w: &[f64; 72], u: &[Vector; 72]| {
                    fit(&p[..n], &u[..n], Some(&w[..n]), Mode::Similarity)
                };
                solve(&w, &u)?;
                w[4] = f64::MIN_POSITIVE;
                assert_eq!(solve(&w, &u).err(), Some(Error::NumericRange));
                w[n - 1] = -f64::from_bits(1);
                assert_eq!(
                    solve(&w, &u).err(),
                    Some(Error::InvalidWeight { index: n - 1 })
                );
                u[6][0] = f64::NAN;
                assert_eq!(solve(&w, &u).err(), Some(Error::InvalidSample { index: 6 }));
                w[n - 1] = 1.;
                assert_eq!(solve(&w, &u).err(), Some(Error::InvalidSample { index: 6 }));
            }
        }
        Ok(())
    }

    #[test]
    fn centered_difference_overflow_is_reported() {
        // 参考侧保持有限，只有负向位移减去正均值时溢出。
        let points = [[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let shifts = [
            [0.; 3],
            [f64::MAX, 0., 0.],
            [-f64::MAX, 0., 0.],
            [f64::MAX, 0., 0.],
        ];
        for weights in [None, Some(&[1.; 4][..])] {
            assert_eq!(
                fit(&points, &shifts, weights, Mode::Similarity).err(),
                Some(Error::NumericRange)
            );
        }
    }

    #[test]
    fn identical_points_are_degenerate_even_if_shift_sum_overflows() {
        let shifts = [[0.; 3], [f64::MAX, 0., 0.], [f64::MAX, 0., 0.]];
        for weights in [None, Some(&[1.; 3][..])] {
            assert_eq!(
                fit(&[[0.; 3]; 3], &shifts, weights, Mode::Rigid).err(),
                Some(Error::Degenerate)
            );
        }
    }

    #[test]
    fn invalid_support_and_reflections_are_reported() {
        let p = [[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let u = [[0.; 3]; 4];
        for mode in [Mode::Rigid, Mode::Similarity] {
            let mirror = p.map(|[x, _, _]| [-2. * x, 0., 0.]);
            assert_eq!(fit(&p, &mirror, None, mode).err(), Some(Error::Reflection));
            for w in [[0.; 4], [1., 1., 0., 0.]] {
                assert_eq!(fit(&p, &u, Some(&w), mode).err(), Some(Error::Degenerate));
            }
            let extreme = [1e308, 1e308, 1e308, 1e-16];
            assert_eq!(
                fit(&p, &u, Some(&extreme), mode).err(),
                Some(Error::NumericRange)
            );
            for bad in [-1., f64::NAN, f64::INFINITY] {
                assert_eq!(
                    fit(&p, &u, Some(&[1., bad, 1., 1.]), mode).err(),
                    Some(Error::InvalidWeight { index: 1 })
                );
            }
            assert_eq!(
                fit(&p, &u[..3], None, mode).err(),
                Some(Error::LengthMismatch)
            );
            assert_eq!(
                fit(&p, &u, Some(&[]), mode).err(),
                Some(Error::LengthMismatch)
            );
            let mut invalid = u;
            invalid[3][0] = f64::INFINITY;
            assert_eq!(
                fit(&p, &invalid, Some(&[1., 1., 1., 0.]), mode).err(),
                Some(Error::InvalidSample { index: 3 })
            );
        }
    }
}
