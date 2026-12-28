//! 二、三水平正交表生成和混合水平表的两两平衡检查。水平下标从零开始。
//!
//! ```
//! use cae_doe::orthogonal::{generate_into, check_balance};
//! let mut matrix = [0; 9 * 4];
//! generate_into(3, 4, &mut matrix)?;
//! check_balance(&matrix, &[3; 4])?;
//! # Ok::<(), cae_doe::orthogonal::Error>(())
//! ```
use std::{fmt, num::NonZeroUsize};

/// 正交设计生成或验证失败，行号和列号从零开始。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 空表、零列或行不完整。
    InvalidShape,
    /// 生成器仅支持二、三水平，行数须为水平数的正整数次幂。
    UnsupportedSeries,
    /// 请求列数超过该行数与水平数能生成的最大列数。
    TooManyFactors { maximum: usize },
    /// 检查表时，各因子的水平数至少为二。
    InvalidLevels { column: usize },
    /// 水平下标越界。
    InvalidEntry { row: usize, column: usize },
    /// 某列各水平出现次数不一致。
    UnbalancedColumn { column: usize },
    /// 某两列各水平组合出现次数不一致。
    UnbalancedPair { first: usize, second: usize },
    /// 计数空间分配失败。
    Capacity,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidShape => f.write_str("invalid orthogonal array dimensions"),
            Self::UnsupportedSeries => f.write_str("unsupported orthogonal array series"),
            Self::TooManyFactors { maximum } => write!(f, "at most {maximum} factors supported"),
            Self::InvalidLevels { column } => write!(f, "invalid level count in column {column}"),
            Self::InvalidEntry { row, column } => {
                write!(f, "invalid level at row {row}, column {column}")
            }
            Self::UnbalancedColumn { column } => write!(f, "unbalanced column {column}"),
            Self::UnbalancedPair { first, second } => {
                write!(f, "unbalanced columns {first} and {second}")
            }
            Self::Capacity => f.write_str("cannot allocate balance counters"),
        }
    }
}
impl std::error::Error for Error {}

fn rows(len: usize, factors: usize) -> Result<usize, Error> {
    if factors == 0 || len == 0 || !len.is_multiple_of(factors) {
        return Err(Error::InvalidShape);
    }
    Ok(len / factors)
}

/// 按行优先写入两两正交的等水平试验表。水平数 q 为 2 或 3，
/// 行数 N = out.len() / factors 为 q 的正整数次幂，最大列数为 (N−1)/(q−1)。
/// 列来自模 q 的线性组合；取更少列时保留同一表的前缀。无堆分配。
///
/// # Errors
/// 维度、系列或列数不合法时返回错误，缓冲区保持原样。
pub fn generate_into(levels: usize, factors: usize, out: &mut [usize]) -> Result<(), Error> {
    generate_into_with_threads(levels, factors, out, NonZeroUsize::MIN)
}

/// 按 [generate_into] 的顺序生成正交表，线程上限包含调用线程。
/// 小表串行生成。每个线程直接写入整行，不另建矩阵。启动线程失败时改用串行。
///
/// # Errors
/// 同 [generate_into]。写入前完成全部参数检查。
pub fn generate_into_with_threads(
    levels: usize,
    factors: usize,
    out: &mut [usize],
    threads: NonZeroUsize,
) -> Result<(), Error> {
    let runs = rows(out.len(), factors)?;
    if !(2..=3).contains(&levels) || runs < levels {
        return Err(Error::UnsupportedSeries);
    }
    let valid = if levels == 2 {
        runs.is_power_of_two()
    } else {
        let mut power = runs;
        while power.is_multiple_of(3) {
            power /= 3;
        }
        power == 1
    };
    if !valid {
        return Err(Error::UnsupportedSeries);
    }
    let maximum = (runs - 1) / (levels - 1);
    if factors > maximum {
        return Err(Error::TooManyFactors { maximum });
    }
    let workers = generation_threads(levels, out.len(), runs, threads.get());
    if workers == 1 {
        fill_rows(levels, factors, 0, out);
    } else {
        fill_blocks(levels, factors, out, workers);
    }
    Ok(())
}

// 二水平只需一次掩码奇偶性计算，每个线程需要更多元素才能摊薄启动成本。
fn generation_threads(levels: usize, entries: usize, runs: usize, budget: usize) -> usize {
    let block = if levels == 2 { 262_144 } else { 65_536 };
    budget.min(runs).min((entries / block).max(1))
}

fn fill_blocks(levels: usize, factors: usize, out: &mut [usize], workers: usize) {
    let rows = (out.len() / factors).div_ceil(workers);
    let completed = std::thread::scope(|scope| {
        let (caller, rest) = out.split_at_mut(rows * factors);
        for (block, chunk) in rest.chunks_mut(rows * factors).enumerate() {
            if std::thread::Builder::new()
                .spawn_scoped(scope, move || {
                    fill_rows(levels, factors, (block + 1) * rows, chunk)
                })
                .is_err()
            {
                return false;
            }
        }
        fill_rows(levels, factors, 0, caller);
        true
    });
    if !completed {
        // 已启动线程都已退出，串行重写不会与先前分块并发。
        fill_rows(levels, factors, 0, out);
    }
}

fn fill_rows(levels: usize, factors: usize, first: usize, out: &mut [usize]) {
    // 前 k 个基坐标最多产生 (q^k−1)/(q−1) 列，只依赖行号的低 k 位。
    // 任意分块从自己的起始行算满一个周期即可，块尾可能只剩部分周期。
    let mut period = levels;
    while period <= factors * (levels - 1) {
        period *= levels;
    }
    // 大周期的复制可能比直接生成更慢，限制首个周期为 128 KiB。
    const LOCAL: usize = 128 * 1024 / size_of::<usize>();
    let mut filled = if period * factors <= LOCAL {
        (period * factors).min(out.len())
    } else {
        out.len()
    };
    for (offset, row) in out[..filled].chunks_exact_mut(factors).enumerate() {
        let index = first + offset;
        if levels == 2 {
            // 列号加一即非零系数掩码。点积只需计算相交位数的奇偶性。
            for (j, x) in row.iter_mut().enumerate() {
                *x = ((index & (j + 1)).count_ones() & 1) as usize;
            }
        } else {
            ternary_row(index, row);
        }
    }
    // 先倍增短周期，随后固定复制源，避免大块复制读取冷数据。
    while filled < out.len() && filled < LOCAL / 2 {
        let count = filled.min(out.len() - filled);
        out.copy_within(..count, filled);
        filled += count;
    }
    if filled < out.len() {
        let (periods, tail) = out.split_at_mut(filled);
        for chunk in tail.chunks_mut(filled) {
            chunk.copy_from_slice(&periods[..chunk.len()]);
        }
    }
}

// 每个方向只选最高非零系数为 1 的代表。新坐标本身和它加减已有各列
// 恰好生成下一组方向；任意两列线性无关，因此九种水平组合等频。
fn ternary_row(mut index: usize, row: &mut [usize]) {
    let mut written = 0;
    while written < row.len() {
        let digit = index % 3;
        index /= 3;
        let (prior, next) = row.split_at_mut(written);
        next[0] = digit;
        for (&x, pair) in prior.iter().zip(next[1..].chunks_mut(2)) {
            pair[0] = (digit + x) % 3;
            if pair.len() == 2 {
                pair[1] = (digit + 3 - x) % 3;
            }
        }
        written = written * 3 + 1;
    }
}

/// 检查行优先矩阵的各列及每对列是否平衡。levels 给出各列水平数，可混合。
/// 单列只查边际频次。允许重复行，所有行等权。
///
/// # Errors
/// 先检查形状、水平数及行优先的首个越界值，再按列号及列对字典序报告
/// 首个失衡。计数工作区分配失败时返回 [Error::Capacity]。
pub fn check_balance(matrix: &[usize], levels: &[usize]) -> Result<(), Error> {
    let width = levels.len();
    let runs = rows(matrix.len(), width)?;
    // 每 64 行占一个位组，每列的组数不会超过行数。位表最多占 8 MiB。
    const MAX_WORDS: usize = (8 << 20) / size_of::<u64>();
    let groups = runs.div_ceil(64) * width;
    if width > 1 && groups <= MAX_WORDS {
        if runs.is_multiple_of(4) && levels.iter().all(|&m| m == 2) {
            return check_packed::<1>(matrix, levels, runs, groups);
        }
        if groups <= MAX_WORDS / 2 && runs.is_multiple_of(9) && levels.iter().all(|&m| m == 3) {
            return check_packed::<2>(matrix, levels, runs, groups);
        }
    }
    check_general(matrix, levels, runs)
}

// 独立编译通用计数循环，避免分派逻辑改变混合水平表的内层循环。
#[inline(never)]
fn check_general(matrix: &[usize], levels: &[usize], runs: usize) -> Result<(), Error> {
    let width = levels.len();
    if let Some(column) = levels.iter().position(|&n| n < 2) {
        return Err(Error::InvalidLevels { column });
    }
    for (row, values) in matrix.chunks_exact(width).enumerate() {
        if let Some(column) = values.iter().zip(levels).position(|(x, n)| x >= n) {
            return Err(Error::InvalidEntry { row, column });
        }
    }
    let mut counts = Vec::new();
    for (column, &n) in levels.iter().enumerate() {
        if !balanced(
            &mut counts,
            runs,
            n,
            matrix.chunks_exact(width).map(|row| row[column]),
        )? {
            return Err(Error::UnbalancedColumn { column });
        }
    }
    for (first, &m) in levels.iter().enumerate() {
        for (second, &n) in levels.iter().enumerate().skip(first + 1) {
            let err = Error::UnbalancedPair { first, second };
            let bins = m.checked_mul(n).ok_or(err)?;
            if !balanced(
                &mut counts,
                runs,
                bins,
                matrix
                    .chunks_exact(width)
                    .map(|row| row[first] * n + row[second]),
            )? {
                return Err(err);
            }
        }
    }
    Ok(())
}

// 仅用于二、三水平，非零水平 1 和 2 各自恰有一位为 1。末组空位补零。
fn check_packed<const BITS: usize>(
    matrix: &[usize],
    levels: &[usize],
    runs: usize,
    groups: usize,
) -> Result<(), Error> {
    let width = levels.len();
    if let Some(index) = matrix.iter().position(|&v| v > BITS) {
        return Err(Error::InvalidEntry {
            row: index / width,
            column: index % width,
        });
    }
    let mut packed = Vec::new();
    if packed.try_reserve_exact(groups).is_err() {
        return check_general(matrix, levels, runs);
    }
    let stride = runs.div_ceil(64);
    let per_level = runs / (BITS + 1);
    let per_pair = per_level / (BITS + 1);
    for column in 0..width {
        let mut counts = [0usize; BITS];
        for block in matrix.chunks(width * 64) {
            let mut bits = [0u64; BITS];
            for row in block.chunks_exact(width) {
                for (shift, word) in bits.iter_mut().enumerate() {
                    *word = (*word << 1) | ((row[column] >> shift) & 1) as u64;
                }
            }
            for (count, word) in counts.iter_mut().zip(bits) {
                *count += word.count_ones() as usize;
            }
            packed.push(bits);
        }
        if counts != [per_level; BITS] {
            return Err(Error::UnbalancedColumn { column });
        }
    }
    for (first, a) in packed.chunks_exact(stride).enumerate() {
        for (second, b) in packed.chunks_exact(stride).enumerate().skip(first + 1) {
            // 边际已平衡，含 0 的格子由其余格子唯一确定。
            let mut counts = [[0usize; BITS]; BITS];
            for (x, y) in a.iter().zip(b) {
                for (&left, row) in x.iter().zip(&mut counts) {
                    for (&right, count) in y.iter().zip(row) {
                        *count += (left & right).count_ones() as usize;
                    }
                }
            }
            if counts != [[per_pair; BITS]; BITS] {
                return Err(Error::UnbalancedPair { first, second });
            }
        }
    }
    Ok(())
}

// 每种组合最多出现 N / bins 次时，总数 N 强制所有频次相等。
fn balanced(
    counts: &mut Vec<usize>,
    runs: usize,
    bins: usize,
    keys: impl Iterator<Item = usize>,
) -> Result<bool, Error> {
    if !runs.is_multiple_of(bins) {
        return Ok(false);
    }
    counts.clear();
    counts.try_reserve(bins).map_err(|_| Error::Capacity)?;
    counts.resize(bins, 0);
    let expected = runs / bins;
    for k in keys {
        counts[k] += 1;
        if counts[k] > expected {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_and_prefixes() -> Result<(), Error> {
        for (q, runs) in [(2, 4), (2, 8), (2, 16), (3, 9), (3, 27)] {
            let cols = (runs - 1) / (q - 1);
            let mut full = vec![99; runs * cols];
            generate_into(q, cols, &mut full)?;
            check_balance(&full, &vec![q; cols])?;
            let mut part = vec![99; runs * (cols - 1)];
            generate_into(q, cols - 1, &mut part)?;
            for (a, b) in full.chunks_exact(cols).zip(part.chunks_exact(cols - 1)) {
                assert_eq!(&a[..cols - 1], b);
            }
        }
        Ok(())
    }

    #[test]
    fn generation_respects_work_and_thread_limits() {
        assert_eq!(generation_threads(2, 524_287, 4096, 4), 1);
        assert_eq!(generation_threads(2, 524_288, 4096, 4), 2);
        assert_eq!(generation_threads(3, 131_071, 2187, 4), 1);
        assert_eq!(generation_threads(3, 131_072, 2187, 4), 2);
        assert_eq!(generation_threads(3, usize::MAX, usize::MAX, 1), 1);
        assert_eq!(generation_threads(3, 6561 * 256, 6561, 12), 12);
        assert_eq!(generation_threads(2, 16_384 * 256, 16_384, usize::MAX), 16);
        assert_eq!(generation_threads(2, usize::MAX, 512, usize::MAX), 512);
    }

    #[test]
    fn uneven_blocks_preserve_row_numbers_and_column_prefixes() -> Result<(), Error> {
        for (q, runs, cols) in [(2, 16, 9), (3, 27, 11)] {
            let mut serial = vec![0; runs * cols];
            let mut parallel = vec![99; runs * cols];
            generate_into(q, cols, &mut serial)?;
            fill_blocks(q, cols, &mut parallel, 10);
            assert_eq!(parallel, serial);
        }
        Ok(())
    }

    #[test]
    fn narrow_blocks_repeat_from_their_own_start() -> Result<(), Error> {
        // 周期分别为 4 和 9，块起点和尾部都可能不对齐。
        for (q, runs, cols) in [(2, 64, 3), (3, 243, 4)] {
            let mut full = vec![0; runs * cols];
            generate_into(q, cols, &mut full)?;
            let mut blocks = vec![99; runs * cols];
            fill_blocks(q, cols, &mut blocks, 3 + q);
            assert_eq!(blocks, full);
            check_balance(&blocks, &vec![q; cols])?;
        }
        // 三水平单列超过固定复制源长度，并以不完整周期结束。
        let mut column = vec![99; 128 * 1024 / size_of::<usize>() - 2];
        fill_rows(3, 1, 1, &mut column);
        assert!(column.iter().enumerate().all(|(i, &x)| x == (i + 1) % 3));
        Ok(())
    }

    #[test]
    fn binary_tail_preserves_column_and_pair_error_order() -> Result<(), Error> {
        // 17 份二因素全因子表，第三列为异或。末尾四行跨出首个 64 位字。
        let mut matrix = [0, 0, 0, 0, 1, 1, 1, 0, 1, 1, 1, 0].repeat(17);
        let levels = [2; 3];
        check_balance(&matrix, &levels)?;
        for row in matrix.chunks_mut(3) {
            row[2] = row[1];
        }
        assert_eq!(
            check_balance(&matrix, &levels),
            Err(Error::UnbalancedPair {
                first: 1,
                second: 2
            })
        );
        matrix[67 * 3] = 0;
        assert_eq!(
            check_balance(&matrix, &levels),
            Err(Error::UnbalancedColumn { column: 0 })
        );
        matrix[66 * 3 + 1] = 2;
        assert_eq!(
            check_balance(&matrix, &levels),
            Err(Error::InvalidEntry { row: 66, column: 1 })
        );
        Ok(())
    }

    #[test]
    fn ternary_tail_preserves_margins_and_error_order() -> Result<(), Error> {
        let levels = [3; 4];
        let mut base = [0; 9 * 4];
        generate_into(3, 4, &mut base)?;
        let mut matrix = base.repeat(8);
        check_balance(&matrix, &levels)?;
        // 仅交换末组两行的第三列，保留各列频次，破坏多个列对。
        matrix.swap(70 * 4 + 2, 71 * 4 + 2);
        assert_eq!(
            check_balance(&matrix, &levels),
            Err(Error::UnbalancedPair {
                first: 0,
                second: 2
            })
        );
        matrix[71 * 4] = 0;
        assert_eq!(
            check_balance(&matrix, &levels),
            Err(Error::UnbalancedColumn { column: 0 })
        );
        matrix[71 * 4] = usize::MAX;
        matrix[70 * 4 + 3] = 3;
        assert_eq!(
            check_balance(&matrix, &levels),
            Err(Error::InvalidEntry { row: 70, column: 3 })
        );
        Ok(())
    }

    #[test]
    fn mixed_balance_and_validation_order() -> Result<(), Error> {
        check_balance(&[0, 0, 1, 0, 0, 1, 1, 1, 0, 2, 1, 2], &[2, 3])?;
        check_balance(&[0, 1, 1, 0], &[2])?;
        assert_eq!(
            check_balance(&[0, 0, 1, 1, 1, 1, 0, 0], &[2, 2]),
            Err(Error::UnbalancedPair {
                first: 0,
                second: 1
            })
        );
        assert_eq!(
            check_balance(&[0, 0, 1, 1], &[2, 2]),
            Err(Error::UnbalancedPair {
                first: 0,
                second: 1
            })
        );
        assert_eq!(
            check_balance(&[0, 0, 0, 1], &[2, 2]),
            Err(Error::UnbalancedColumn { column: 0 })
        );
        assert_eq!(
            check_balance(&[0, 0, 0, 2], &[2, 2]),
            Err(Error::InvalidEntry { row: 1, column: 1 })
        );
        assert_eq!(
            check_balance(&[0], &[usize::MAX]),
            Err(Error::UnbalancedColumn { column: 0 })
        );
        assert_eq!(
            check_balance(&[0], &[1]),
            Err(Error::InvalidLevels { column: 0 })
        );
        assert_eq!(check_balance(&[], &[]), Err(Error::InvalidShape));
        Ok(())
    }

    #[test]
    fn invalid_series_never_overwrites_output() {
        let mut out = [99; 8];
        for (levels, cols, error) in [
            (2, 0, Error::InvalidShape),
            (2, 3, Error::InvalidShape),
            (4, 2, Error::UnsupportedSeries),
            (3, 2, Error::UnsupportedSeries),
            (2, 4, Error::TooManyFactors { maximum: 1 }),
        ] {
            assert_eq!(generate_into(levels, cols, &mut out), Err(error));
            assert_eq!(
                generate_into_with_threads(levels, cols, &mut out, NonZeroUsize::MAX),
                Err(error)
            );
            assert_eq!(out, [99; 8]);
        }
    }
}
