//! 试验设计、非支配分层、方差分析与统计推断。设计矩阵的水平下标从零开始。
//!
//! ```
//! use cae_doe::Design;
//!
//! let design = Design::full_factorial(&[2, 3])?;
//! let mut point = [0; 2];
//! design.row_into(4, &mut point)?;
//! assert_eq!(point, [1, 1]);
//!
//! // 三水平设计可直接查表得到响应面编码。
//! let design = Design::face_centered(2, 1)?;
//! design.row_into(4, &mut point)?;
//! assert_eq!(point.map(|i| [-1., 0., 1.][i]), [-1., 0.]);
//! # Ok::<(), cae_doe::Error>(())
//! ```

pub mod anova;
pub mod inference;
pub mod orthogonal;
pub mod pareto;

/// 设计参数或取行错误。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 因子数不在所选设计的支持范围内。
    FactorCount,
    /// 指定因子的水平数不足二，下标从零开始。
    TooFewLevels { factor: usize },
    /// 响应面设计至少需要一个中心点。
    MissingCenter,
    /// 总行数超过 usize 范围。
    RunCountOverflow,
    /// 请求的零基行号超出设计范围。
    RowOutOfBounds,
    /// 单行长度与因子数不符，或批量缓冲区未包含完整行。
    OutputLength,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FactorCount => f.write_str("unsupported factor count"),
            Self::TooFewLevels { factor } => write!(f, "factor {factor} needs at least two levels"),
            Self::MissingCenter => f.write_str("at least one center run is required"),
            Self::RunCountOverflow => f.write_str("run count exceeds usize"),
            Self::RowOutOfBounds => f.write_str("row out of bounds"),
            Self::OutputLength => f.write_str("invalid design output length"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug)]
enum Layout<'a> {
    Factorial(&'a [usize]),
    Binary,
    Composite { corners: usize },
    Pairs,
}

/// 不保存矩阵的试验设计。全因子设计借用水平数，其余设计只保存计数。
#[derive(Clone, Copy, Debug)]
pub struct Design<'a> {
    layout: Layout<'a>,
    factors: usize,
    runs: usize,
}

fn factorial_size(counts: impl ExactSizeIterator<Item = usize>) -> Result<usize, Error> {
    if counts.len() == 0 {
        return Err(Error::FactorCount);
    }
    let mut runs = 1usize;
    for (factor, count) in counts.enumerate() {
        if count < 2 {
            return Err(Error::TooFewLevels { factor });
        }
        runs = runs.checked_mul(count).ok_or(Error::RunCountOverflow)?;
    }
    Ok(runs)
}

// 从末列向首列取混合进制的各位。下标输出和值输出共享同一进位次序。
fn take_digit(row: &mut usize, base: usize) -> usize {
    let digit = *row % base;
    *row /= base;
    digit
}

fn binary_digit(row: usize, bit: usize) -> usize {
    (row >> bit) & 1
}

/// 逐行生成全因子试验的水平值，末列变化最快。水平按输入顺序使用，不去重。
/// 可先用迭代器的 `len()` 检查总行数。每次取行才分配该行，不创建中间下标矩阵。
/// 需要按行号直接访问时使用 [Design::full_factorial]。
///
/// # Errors
/// 无因子、任一因子不足两个水平或行数乘积溢出时，返回与 [Design::full_factorial] 相同的错误。
///
/// ```
/// let levels: &[&[i32]] = &[&[10, 20], &[4, 6, 8]];
/// let mut rows = cae_doe::factorial_rows(levels)?;
/// assert_eq!(rows.len(), 6);
/// assert_eq!(rows.nth(3), Some(vec![20, 4]));
/// # Ok::<(), cae_doe::Error>(())
/// ```
#[inline]
pub fn factorial_rows<T: Copy>(
    levels: &[&[T]],
) -> Result<impl ExactSizeIterator<Item = Vec<T>>, Error> {
    let runs = factorial_size(levels.iter().map(|column| column.len()))?;
    let binary = levels.iter().all(|col| col.len() == 2);
    Ok((0..runs).map(move |mut index| {
        if binary {
            return levels
                .iter()
                .enumerate()
                .map(|(i, column)| column[binary_digit(index, levels.len() - 1 - i)])
                .collect();
        }
        let mut row = vec![levels[0][0]; levels.len()];
        for (slot, column) in row.iter_mut().zip(levels).rev() {
            *slot = column[take_digit(&mut index, column.len())];
        }
        row
    }))
}

impl<'a> Design<'a> {
    /// 全因子设计，最后一个因子的水平变化最快。
    /// 至少一个因子，每个因子至少两个水平，总行数必须能用 usize 表示。
    pub fn full_factorial(levels: &'a [usize]) -> Result<Self, Error> {
        let runs = factorial_size(levels.iter().copied())?;
        Ok(Self {
            layout: if levels.iter().all(|&count| count == 2) {
                Layout::Binary
            } else {
                Layout::Factorial(levels)
            },
            factors: levels.len(),
            runs,
        })
    }

    /// 每行的因子数。
    pub fn factors(&self) -> usize {
        self.factors
    }

    /// 总行数，含所有重复中心点。
    pub fn runs(&self) -> usize {
        self.runs
    }

    /// 写入第 row 行的水平下标。三水平设计用 0、1、2 表示低、中、高。
    /// 行号从零开始，越界或输出长度不等于因子数时返回错误，输出保持原样。
    #[inline]
    pub fn row_into(&self, row: usize, out: &mut [usize]) -> Result<(), Error> {
        if row >= self.runs {
            return Err(Error::RowOutOfBounds);
        }
        if out.len() != self.factors {
            return Err(Error::OutputLength);
        }
        self.write_row(row, out);
        Ok(())
    }

    /// 从 start 行起按行优先写入连续试验点，行数由缓冲区长度决定。
    /// 长度必须为因子数的整数倍，空缓冲区允许从末尾开始。
    /// 长度错误或范围越界时不改变输出。
    pub fn rows_into(&self, start: usize, out: &mut [usize]) -> Result<(), Error> {
        if !out.len().is_multiple_of(self.factors) {
            return Err(Error::OutputLength);
        }
        let count = out.len() / self.factors;
        if start > self.runs || count > self.runs - start {
            return Err(Error::RowOutOfBounds);
        }
        let end = start + count;
        if let Layout::Pairs = self.layout {
            // 先统一填中水平，再按每对四行与请求范围的交集写两列。
            // 中心点无需另写，行号很大时也不按重复次数遍历。
            out.fill(1);
            let mut row = 0;
            for first in 0..self.factors - 1 {
                for second in first + 1..self.factors {
                    if row >= end {
                        return Ok(());
                    }
                    for index in row.max(start)..(row + 4).min(end) {
                        let base = (index - start) * self.factors;
                        out[base + first] = extreme(index >> 1);
                        out[base + second] = extreme(index);
                    }
                    row += 4;
                }
            }
            return Ok(());
        }
        if let Layout::Composite { corners } = self.layout {
            let split = corners.saturating_sub(start).min(count) * self.factors;
            let (cube, rest) = out.split_at_mut(split);
            for (row, point) in (start..end).zip(cube.chunks_exact_mut(self.factors)) {
                write_corner(row, point);
            }
            rest.fill(1);
            // 非角点行只有轴点需要覆写一列。
            let axes = start.saturating_sub(corners)..2 * self.factors;
            for (axis, point) in axes.zip(rest.chunks_exact_mut(self.factors)) {
                point[axis / 2] = extreme(axis);
            }
            return Ok(());
        }
        for (index, point) in (start..end).zip(out.chunks_exact_mut(self.factors)) {
            self.write_row(index, point);
        }
        Ok(())
    }

    #[inline]
    fn write_row(&self, row: usize, out: &mut [usize]) {
        match self.layout {
            Layout::Factorial(levels) => {
                let mut index = row;
                for (value, &count) in out.iter_mut().zip(levels).rev() {
                    *value = take_digit(&mut index, count);
                }
            }
            Layout::Binary => {
                for (bit, value) in out.iter_mut().rev().enumerate() {
                    *value = binary_digit(row, bit);
                }
            }
            Layout::Composite { corners } if row < corners => write_corner(row, out),
            Layout::Composite { corners } => {
                out.fill(1);
                let axis = row - corners;
                if let Some(value) = out.get_mut(axis / 2) {
                    *value = extreme(axis);
                }
            }
            Layout::Pairs => {
                out.fill(1);
                // 每对因子占四行。跳过以同一因子开头的整组，余下行是中心点。
                let mut pair = row / 4;
                for first in 0..self.factors - 1 {
                    let width = self.factors - first - 1;
                    if pair < width {
                        out[first] = extreme(row >> 1);
                        out[first + 1 + pair] = extreme(row);
                        break;
                    }
                    pair -= width;
                }
            }
        }
    }
}

fn write_corner(row: usize, out: &mut [usize]) {
    for (bit, value) in out.iter_mut().rev().enumerate() {
        *value = extreme(row >> bit);
    }
}

fn extreme(index: usize) -> usize {
    (index & 1) * 2
}

impl Design<'static> {
    /// 面心中心复合设计。至少两个因子，先列全因子角点，再逐轴列低、高点。
    /// 最后追加至少一个中心点，总行数必须能用 usize 表示。
    pub fn face_centered(factors: usize, centers: usize) -> Result<Self, Error> {
        if factors < 2 {
            return Err(Error::FactorCount);
        }
        if factors >= usize::BITS as usize {
            return Err(Error::RunCountOverflow);
        }
        let corners = 1usize << factors;
        Self::surface(
            Layout::Composite { corners },
            factors,
            corners + 2 * factors,
            centers,
        )
    }

    /// 三到五因子的 Box–Behnken 设计。按字典序枚举因子对，每对依次取
    /// 低低、低高、高低、高高，其余因子取中水平。最后追加至少一个中心点。
    /// 总行数必须能用 usize 表示。
    pub fn box_behnken(factors: usize, centers: usize) -> Result<Self, Error> {
        if !(3..=5).contains(&factors) {
            return Err(Error::FactorCount);
        }
        Self::surface(Layout::Pairs, factors, 2 * factors * (factors - 1), centers)
    }

    fn surface(
        layout: Layout<'static>,
        factors: usize,
        base: usize,
        centers: usize,
    ) -> Result<Self, Error> {
        if centers == 0 {
            return Err(Error::MissingCenter);
        }
        let runs = base.checked_add(centers).ok_or(Error::RunCountOverflow)?;
        Ok(Self {
            layout,
            factors,
            runs,
        })
    }
}

#[cfg(test)]
mod tests;
