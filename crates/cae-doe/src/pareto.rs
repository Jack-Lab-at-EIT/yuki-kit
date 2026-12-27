//! Pareto 支配、非支配前沿和分层。逐列指定优化方向，直接比较有限值。
//!
//! ```
//! use cae_doe::pareto::{Direction::*, front, ranks};
//! let goals = [Minimize, Maximize];
//! let points = [2., 3., 1., 3., 4., 5.];
//! assert_eq!(front(&points, &goals)?, [1, 2]);
//! assert_eq!(ranks(&points, &goals)?, [1, 0, 0]);
//! # Ok::<(), cae_doe::pareto::Error>(())
//! ```

use std::cmp::Ordering;
use std::collections::VecDeque;
use std::fmt;

/// 单个目标的优化方向。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// 值越小越好。
    Minimize,
    /// 值越大越好。
    Maximize,
}

impl Direction {
    fn key(self, x: f64) -> f64 {
        match self {
            Self::Minimize => x,
            Self::Maximize => -x,
        }
    }
}

/// 输入与容量错误，下标从零开始。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 没有目标，或数据列数与目标数不符。
    InvalidShape,
    /// 按行优先顺序遇到的首个非有限值。
    NonFinite { row: usize, column: usize },
    /// 无法分配工作区或输出。
    Capacity,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidShape => f.write_str("invalid objective dimensions"),
            Self::NonFinite { row, column } => {
                write!(f, "non-finite objective at row {row}, column {column}")
            }
            Self::Capacity => f.write_str("cannot allocate Pareto workspace"),
        }
    }
}

impl std::error::Error for Error {}

fn validate(values: &[f64], width: usize, start: usize) -> Result<(), Error> {
    if let Some(i) = values.iter().position(|x| !x.is_finite()) {
        return Err(Error::NonFinite {
            row: start + i / width,
            column: i % width,
        });
    }
    Ok(())
}

/// 当 a 在所有目标上都不差于 b 且至少一项更优时返回真。相等行互不支配。
///
/// # Errors
/// 三个切片须等长、非空。拒绝非有限目标值，a 和 b 的行号分别为 0 和 1。
pub fn dominates(a: &[f64], b: &[f64], directions: &[Direction]) -> Result<bool, Error> {
    let width = directions.len();
    if width == 0 || a.len() != width || b.len() != width {
        return Err(Error::InvalidShape);
    }
    validate(a, width, 0)?;
    validate(b, width, 1)?;
    Ok(dominates_valid(a, b, directions))
}

fn dominates_valid(a: &[f64], b: &[f64], directions: &[Direction]) -> bool {
    let mut strict = false;
    for ((&x, &y), &direction) in a.iter().zip(b).zip(directions) {
        let x = direction.key(x);
        let y = direction.key(y);
        if x > y {
            return false;
        }
        strict |= x < y;
    }
    strict
}

fn reserve<T>(len: usize) -> Result<Vec<T>, Error> {
    let mut out = Vec::new();
    out.try_reserve_exact(len).map_err(|_| Error::Capacity)?;
    Ok(out)
}

/// 返回首层非支配行的零基下标，保留输入顺序与重复点。允许零行。
///
/// # Errors
/// 与 [ranks] 相同。数据为行优先，列数由 directions 决定。
pub fn front(values: &[f64], directions: &[Direction]) -> Result<Vec<usize>, Error> {
    // 单目标的前沿就是所有并列最优行，无需排序。
    if let &[direction] = directions {
        validate(values, 1, 0)?;
        let mut result = reserve(values.len())?;
        let mut best = f64::INFINITY;
        for (i, &value) in values.iter().enumerate() {
            let key = direction.key(value);
            if key < best {
                result.clear();
                best = key;
            }
            if key == best {
                result.push(i);
            }
        }
        return Ok(result);
    }
    let mut result = classify(values, directions, true)?;
    let mut n = 0;
    for i in 0..result.len() {
        if result[i] == 0 {
            result[n] = i;
            n += 1;
        }
    }
    result.truncate(n);
    Ok(result)
}

/// 按原行序返回非支配层号。第 0 层为前沿，逐次剔除前沿得到后续各层。
/// 行优先输入，列数由 directions 决定。重复行同层，空表返回空向量。
///
/// # Errors
/// 拒绝空方向列表、不完整行和非有限目标。分配失败返回 [Error::Capacity]。
pub fn ranks(values: &[f64], directions: &[Direction]) -> Result<Vec<usize>, Error> {
    classify(values, directions, false)
}

fn classify(
    values: &[f64],
    directions: &[Direction],
    front_only: bool,
) -> Result<Vec<usize>, Error> {
    let width = directions.len();
    if width == 0 || !values.len().is_multiple_of(width) {
        return Err(Error::InvalidShape);
    }
    validate(values, width, 0)?;
    let len = values.len() / width;
    let mut order = reserve(len)?;
    order.extend(0..len);
    let mut result = reserve(len)?;
    result.resize(len, 0);
    if let &[direction] = directions {
        order.sort_unstable_by(|&i, &j| {
            direction
                .key(values[i])
                .partial_cmp(&direction.key(values[j]))
                .unwrap_or(Ordering::Equal)
        });
        // 单目标每遇到一个不同值才进入下一层。
        let mut rank = 0;
        for pair in order.windows(2) {
            rank += usize::from(values[pair[0]] != values[pair[1]]);
            result[pair[1]] = rank;
        }
        return Ok(result);
    }
    let limit = if front_only { 1 } else { len };
    if let &[dx, dy] = directions {
        let rows = values.as_chunks::<2>().0;
        order.sort_unstable_by(|&i, &j| compare(&rows[i], &rows[j], &[dx, dy]));
        rank_two(rows, &order, dy, limit, &mut result)?;
        return Ok(result);
    }
    // 小表直接扫描更便宜，首层查询通常比完整分层更晚受益。
    if let &[dx, dy, dz] = directions
        && len >= if front_only { 512 } else { 128 }
    {
        let rows = values.as_chunks::<3>().0;
        order.sort_unstable_by(|&i, &j| compare(&rows[i], &rows[j], &[dx, dy, dz]));
        rank_three(rows, &order, [dy, dz], limit, &mut result)?;
        return Ok(result);
    }
    let row = |i: usize| &values[i * width..][..width];
    order.sort_unstable_by(|&i, &j| compare(row(i), row(j), directions));
    // 每层用行号串成单链。重复点只保留一个代表，首层查询不存被支配点。
    let mut heads = reserve(limit)?;
    let mut previous = reserve(len)?;
    previous.resize(len, usize::MAX);
    for (position, &i) in order.iter().enumerate() {
        let current = row(i);
        if position != 0 && current == row(order[position - 1]) {
            result[i] = result[order[position - 1]];
            continue;
        }
        // 支配者的每个前层都有支配它的点，故可二分找首个无支配者的层。
        let (mut lo, mut hi) = (0, heads.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let mut j = heads[mid];
            while j != usize::MAX {
                // 字典序和去重已保证首项不差且至少一项严格更优。
                if row(j)[1..]
                    .iter()
                    .zip(&current[1..])
                    .zip(&directions[1..])
                    .all(|((&x, &y), &direction)| direction.key(x) <= direction.key(y))
                {
                    break;
                }
                j = previous[j];
            }
            if j == usize::MAX {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        if lo < heads.len() {
            previous[i] = heads[lo];
            heads[lo] = i;
        } else if lo < limit {
            heads.push(i);
        }
        result[i] = lo;
    }
    Ok(result)
}

// 按优化方向作字典序比较，支配者一定在前，正负零按数值相等处理。
#[inline]
fn compare(a: &[f64], b: &[f64], directions: &[Direction]) -> Ordering {
    for ((&x, &y), &dir) in a.iter().zip(b).zip(directions) {
        if x != y {
            return if dir.key(x) < dir.key(y) {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
    }
    Ordering::Equal
}

fn rank_two(
    rows: &[[f64; 2]],
    order: &[usize],
    dy: Direction,
    limit: usize,
    result: &mut [usize],
) -> Result<(), Error> {
    // 各层第二目标的最优值单调不减，首层查询只保存当前最优值。
    let mut tails = reserve(limit)?;
    for (position, &i) in order.iter().enumerate() {
        let current = rows[i];
        if position != 0 && current == rows[order[position - 1]] {
            result[i] = result[order[position - 1]];
            continue;
        }
        let key = dy.key(current[1]);
        // 末层也能支配当前行时无需二分，长支配链逐行追加。
        let rank = match tails.split_last() {
            Some((&last, prefix)) if key < last => prefix.partition_point(|&v| v <= key),
            _ => tails.len(),
        };
        if rank < tails.len() {
            tails[rank] = key;
        } else if rank < limit {
            tails.push(key);
        }
        result[i] = rank;
    }
    Ok(())
}

fn rank_three(
    rows: &[[f64; 3]],
    order: &[usize],
    [dy, dz]: [Direction; 2],
    limit: usize,
    result: &mut [usize],
) -> Result<(), Error> {
    let mut layers: Vec<Projection> = Vec::new();
    for (position, &i) in order.iter().enumerate() {
        let current = rows[i];
        if position != 0 && current == rows[order[position - 1]] {
            result[i] = result[order[position - 1]];
            continue;
        }
        let point = [dy.key(current[1]), dz.key(current[2])];
        let rank = match layers.split_last() {
            None => 0,
            Some((last, _)) if last.covers(point) => layers.len(),
            Some((_, prefix)) => prefix.partition_point(|layer| layer.covers(point)),
        };
        result[i] = rank;
        if rank < layers.len() {
            layers[rank].insert(point)?;
        } else if rank < limit {
            layers.try_reserve(1).map_err(|_| Error::Capacity)?;
            layers.push(Projection::One(point));
        }
    }
    Ok(())
}

// 字典序保证前序行的首列不差。每层仅保存后两列的非支配投影，
// 按 y 递增、z 递减排列。单点层直接存值，避免长支配链逐层分配。
enum Projection {
    One([f64; 2]),
    Many(VecDeque<[f64; 2]>),
}

impl Projection {
    fn covers(&self, [y, z]: [f64; 2]) -> bool {
        match self {
            Self::One(p) => p[0] <= y && p[1] <= z,
            Self::Many(points) => {
                let end = points.partition_point(|p| p[0] <= y);
                end != 0 && points[end - 1][1] <= z
            }
        }
    }
    // 新点未被本层覆盖。它在投影上覆盖的旧点必定连续，移除不改变已输出的层号。
    fn insert(&mut self, point: [f64; 2]) -> Result<(), Error> {
        let [y, z] = point;
        let points = match self {
            Self::One(old) if y <= old[0] && z <= old[1] => {
                *old = point;
                return Ok(());
            }
            Self::One(old) => {
                let mut pair = VecDeque::new();
                pair.try_reserve(2).map_err(|_| Error::Capacity)?;
                pair.extend(if y < old[0] {
                    [point, *old]
                } else {
                    [*old, point]
                });
                *self = Self::Many(pair);
                return Ok(());
            }
            Self::Many(v) => v,
        };
        let start = points.partition_point(|p| p[0] < y);
        let remove = points.partition_point(|p| p[1] >= z) - start;
        if remove == 0 {
            points.try_reserve(1).map_err(|_| Error::Capacity)?;
            points.insert(start, point);
        } else {
            points[start] = point;
            points.drain(start + 1..start + remove);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Direction::*, *};

    #[test]
    fn duplicates_ties_and_extremes() -> Result<(), Error> {
        let d = [Minimize, Maximize];
        let v = [1., 2., -0., 2., 0., 2., 0., 1., 1., 1., f64::MAX, f64::MAX];
        assert_eq!(front(&v, &d)?, [1, 2, 5]);
        assert_eq!(ranks(&v, &d)?, [1, 0, 0, 1, 2, 0]);
        assert!(!dominates(&v[2..4], &v[4..6], &d)?);
        assert!(dominates(&[-f64::MAX, 1.], &[f64::MAX, 1.], &d)?);
        assert_eq!(ranks(&[3., 2., 2., 7.], &[Maximize])?, [1, 2, 2, 0]);
        assert!(front(&[], &d)?.is_empty());
        Ok(())
    }

    #[test]
    fn one_objective_keeps_ties_in_input_order() -> Result<(), Error> {
        let v = [-1., -1., -0., -f64::MAX, 0., -f64::MAX];
        assert_eq!(front(&v, &[Maximize])?, [2, 4]);
        assert_eq!(front(&v, &[Minimize])?, [3, 5]);
        assert_eq!(ranks(&v, &[Maximize])?, [1, 1, 0, 2, 0, 2]);
        assert!(front(&[], &[Minimize])?.is_empty());
        assert!(ranks(&[], &[Maximize])?.is_empty());
        assert_eq!(
            front(&[f64::MAX, f64::INFINITY, f64::NAN], &[Maximize]),
            Err(Error::NonFinite { row: 1, column: 0 })
        );
        Ok(())
    }

    #[test]
    fn layers_preserve_duplicates_and_mixed_directions() -> Result<(), Error> {
        let d = [Minimize, Maximize, Minimize, Maximize];
        let rows = [
            [3., -3., 3., -3.],
            [0., 0., 0., -0.],
            [1., -1., 1., -1.],
            [2., -2., 2., -2.],
            [-0., -0., -0., 0.],
            [0., 1., 1., 1.],
            [1., -1., 1., -1.],
            [4., -4., 4., -4.],
        ];
        assert_eq!(front(rows.as_flattened(), &d)?, [1, 4, 5]);
        assert_eq!(ranks(rows.as_flattened(), &d)?, [3, 0, 1, 2, 0, 0, 1, 4]);
        Ok(())
    }

    #[test]
    fn projected_layers_match_small_scan_with_ties() -> Result<(), Error> {
        // 后两列包含相同坐标、反向坐标和一次覆盖多个旧投影的点。
        let rows = [
            [0., 1., 5.],
            [1., 3., 3.],
            [2., 2., 4.],
            [3., 4., 2.],
            [4., 2., 2.],
            [5., 2., 2.],
            [6., 1., 1.],
            [6., 1., -0.],
            [6., 1., 0.],
            [7., 5., 6.],
        ];
        for mask in 0..8 {
            let d = std::array::from_fn::<_, 3, _>(|i| {
                if mask & (1 << i) == 0 {
                    Minimize
                } else {
                    Maximize
                }
            });
            let expected = ranks(rows.as_flattened(), &d)?;
            let key = |i: usize| std::array::from_fn::<_, 3, _>(|k| d[k].key(rows[i][k]));
            let mut order: Vec<_> = (0..rows.len()).collect();
            order.sort_unstable_by(|&i, &j| key(i).partial_cmp(&key(j)).unwrap_or(Ordering::Equal));
            let mut result = [0; 10];
            rank_three(&rows, &order, [d[1], d[2]], rows.len(), &mut result)?;
            assert_eq!(result.as_slice(), expected);
            rank_three(&rows, &order, [d[1], d[2]], 1, &mut result)?;
            assert_eq!(
                result.as_slice(),
                expected.iter().map(|&r| r.min(1)).collect::<Vec<_>>()
            );
        }
        // 跨过两个公开入口的阈值。相同首列下按另两列排序，重复点须全部保留。
        let mut many = [[1., 1., 1.]; 512];
        many[511] = [1., 0., 0.];
        assert_eq!(front(many.as_flattened(), &[Minimize; 3])?, [511]);
        let result = ranks(many.as_flattened(), &[Minimize; 3])?;
        assert!(result[..511].iter().all(|&r| r == 1));
        assert_eq!(result[511], 0);
        Ok(())
    }

    #[test]
    fn matches_successive_removal() -> Result<(), Error> {
        let data: Vec<_> = (0..17)
            .flat_map(|i| [(i % 4) as f64, (i * 7 % 5) as f64, (i * 11 % 3) as f64])
            .collect();
        for width in 1..=3 {
            let d = &[Maximize, Minimize, Minimize][..width];
            let v: Vec<_> = data
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|r| r[..width].iter().copied())
                .collect();
            let points: Vec<_> = v.chunks_exact(width).collect();
            let mut remaining: Vec<_> = (0..points.len()).collect();
            let mut got = vec![0; points.len()];
            let mut layer = 0;
            while !remaining.is_empty() {
                let mut selected = Vec::new();
                for &i in &remaining {
                    let mut beaten = false;
                    for &j in &remaining {
                        beaten |= dominates(points[j], points[i], d)?;
                    }
                    if !beaten {
                        selected.push(i);
                        got[i] = layer;
                    }
                }
                assert!(!selected.is_empty());
                if layer == 0 {
                    assert_eq!(front(&v, d)?, selected);
                }
                remaining.retain(|i| !selected.contains(i));
                layer += 1;
            }
            assert_eq!(ranks(&v, d)?, got);
        }
        Ok(())
    }

    #[test]
    fn rejects_bad_dimensions_and_nonfinite_rows() {
        assert_eq!(ranks(&[], &[]), Err(Error::InvalidShape));
        assert_eq!(
            front(&[1.], &[Minimize, Maximize]),
            Err(Error::InvalidShape)
        );
        assert_eq!(dominates(&[], &[], &[]), Err(Error::InvalidShape));
        assert_eq!(
            dominates(&[0.], &[f64::INFINITY], &[Minimize]),
            Err(Error::NonFinite { row: 1, column: 0 })
        );
        assert_eq!(
            front(&[0., 0., 1., f64::NAN], &[Minimize; 2]),
            Err(Error::NonFinite { row: 1, column: 1 })
        );
    }
}
