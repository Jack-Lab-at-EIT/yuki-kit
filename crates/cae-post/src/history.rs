//! 按采样顺序查找信号首次达到或超过阈值的位置。信号可以回退，无需排序。

use std::fmt;

/// 首次命中的位置。下标对应原始记录，缺测行也占用下标。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    /// 第一条有效记录已经超过目标，无法推断更早的穿越时刻。
    InitialAbove { index: usize },
    /// 首次达到目标的记录恰好等于目标。
    Exact { index: usize },
    /// 目标在两条相邻有效记录之间。fraction 为从 before 走向 after 的比例。
    Between {
        before: usize,
        after: usize,
        fraction: f64,
    },
}

impl Hit {
    /// 在同序的另一列上求值，例如用同一位置分别读取时间和温度。
    /// [Self::InitialAbove] 取首个有效样本，要求完整区间时调用方应先排除此情形。
    /// [Self::Between] 使用已舍入到 f64 的比例，即使比例舍入为端点也仍检查两行。
    ///
    /// # Errors
    /// 所需行不存在、取值非有限，或传入的区间下标和比例不合法时返回错误。
    pub fn interpolate(self, values: &[f64]) -> Result<f64, Error> {
        let read = |index: usize| {
            let &value = values.get(index).ok_or(Error::MissingValue { index })?;
            if value.is_finite() {
                Ok(value)
            } else {
                Err(Error::NonFiniteValue { index })
            }
        };
        match self {
            Self::InitialAbove { index } | Self::Exact { index } => read(index),
            Self::Between {
                before,
                after,
                fraction,
            } => {
                if before >= after || !(0.0..=1.0).contains(&fraction) {
                    return Err(Error::InvalidBracket);
                }
                let (a, b) = (read(before)?, read(after)?);
                Ok(crate::blend(a, b, fraction))
            }
        }
    }
}

/// 定位与插值错误。目标和数据行的下标均从零开始。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 目标非有限。
    NonFiniteTarget { index: usize },
    /// 当前目标小于前一个目标。
    UnsortedTarget { index: usize },
    /// 已访问的信号样本非有限。缺测须由访问器返回 None。
    NonFiniteSample { index: usize },
    /// 伴随列没有这一行。
    MissingValue { index: usize },
    /// 伴随列在命中位置的值非有限。
    NonFiniteValue { index: usize },
    /// 手动构造的区间下标未递增，或比例不在闭区间 [0, 1]。
    InvalidBracket,
    /// 无法分配批量查询的输出。
    Capacity,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteTarget { index } => write!(f, "non-finite target at index {index}"),
            Self::UnsortedTarget { index } => write!(f, "decreasing target at index {index}"),
            Self::NonFiniteSample { index } => write!(f, "non-finite sample at row {index}"),
            Self::MissingValue { index } => write!(f, "missing value at row {index}"),
            Self::NonFiniteValue { index } => write!(f, "non-finite value at row {index}"),
            Self::InvalidBracket => f.write_str("invalid interpolation bracket"),
            Self::Capacity => f.write_str("cannot allocate history results"),
        }
    }
}

impl std::error::Error for Error {}

/// 查找第一个大于或等于目标的有效样本。访问器返回 None 时跳过该行。
/// 未达到目标返回 None，不外推。首次命中后停止读取，不分配堆内存。
///
/// # Errors
/// 目标或已访问的有效样本非有限时返回错误。
pub fn first_reach_by<T>(
    rows: &[T],
    target: f64,
    sample: impl FnMut(&T) -> Option<f64>,
) -> Result<Option<Hit>, Error> {
    if !target.is_finite() {
        return Err(Error::NonFiniteTarget { index: 0 });
    }
    let mut output = None;
    scan(rows, &[target], sample, |hit| output = Some(hit))?;
    Ok(output)
}

/// 一次扫描 [first_reach_by] 的多个目标，结果按目标顺序返回。目标允许重复。
/// 所有目标命中后停止读取。n 行、m 个目标耗时 O(n + m)，仅分配输出。
///
/// # Errors
/// 目标非有限、未按非递减顺序排列、已访问的有效样本非有限或输出分配失败时返回错误。
pub fn first_reaches_by<T>(
    rows: &[T],
    targets: &[f64],
    sample: impl FnMut(&T) -> Option<f64>,
) -> Result<Vec<Option<Hit>>, Error> {
    let mut output = Vec::new();
    output
        .try_reserve_exact(targets.len())
        .map_err(|_| Error::Capacity)?;
    validate_targets(targets)?;
    scan(rows, targets, sample, |hit| output.push(Some(hit)))?;
    // 命中项总是连续前缀，只需填充未达到的尾部。
    output.resize(targets.len(), None);
    Ok(output)
}

fn validate_targets(targets: &[f64]) -> Result<(), Error> {
    let mut last = f64::NEG_INFINITY;
    // 非递减块只需检查首末值有限。失败时从块首按原顺序报告错误，短尾直接逐项检查。
    let mut start = 0;
    while targets.len() - start >= 32 {
        let end = (start + 1024).min(targets.len());
        let chunk = &targets[start..end];
        if !chunk[0].is_finite()
            || chunk[0] < last
            || !targets[end - 1].is_finite()
            || !chunk
                .windows(2)
                .fold(true, |ok, pair| ok & (pair[0] <= pair[1]))
        {
            break;
        }
        last = targets[end - 1];
        start = end;
    }
    for (offset, &target) in targets[start..].iter().enumerate() {
        let index = start + offset;
        if !target.is_finite() {
            return Err(Error::NonFiniteTarget { index });
        }
        if target < last {
            return Err(Error::UnsortedTarget { index });
        }
        last = target;
    }
    Ok(())
}

// 调用方已校验目标，访问器只读取达到最后一个目标所需的信号前缀。
fn scan<T>(
    rows: &[T],
    targets: &[f64],
    mut sample: impl FnMut(&T) -> Option<f64>,
    mut emit: impl FnMut(Hit),
) -> Result<(), Error> {
    let mut pending = targets.iter().copied();
    let Some(mut target) = pending.next() else {
        return Ok(());
    };
    let mut previous: Option<(usize, f64)> = None;
    for (index, row) in rows.iter().enumerate() {
        let Some(current) = sample(row) else { continue };
        if !current.is_finite() {
            return Err(Error::NonFiniteSample { index });
        }
        // 尚未命中的目标均高于之前所有样本。即使发生回退，也要用最近的有效行插值。
        while current >= target {
            emit(if current == target {
                Hit::Exact { index }
            } else if let Some((before, low)) = previous {
                let span = current - low;
                let fraction = if span.is_finite() {
                    (target - low) / span
                } else {
                    // 跨零的区间宽度可能超过 f64 的上限，先同时减半。
                    (target * 0.5 - low * 0.5) / (current * 0.5 - low * 0.5)
                };
                Hit::Between {
                    before,
                    after: index,
                    fraction,
                }
            } else {
                Hit::InitialAbove { index }
            });
            let Some(next) = pending.next() else {
                return Ok(());
            };
            target = next;
        }
        previous = Some((index, current));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_blocks_validate_before_reading_rows() {
        let mut targets = vec![0.; 2080];
        let mut reads = 0;
        let mut query = |ts: &[f64]| {
            first_reaches_by(&[1.], ts, |&v| {
                reads += 1;
                Some(v)
            })
        };
        targets[2048] = f64::INFINITY;
        targets[2047] = f64::NEG_INFINITY;
        targets[1024] = -1.;
        assert_eq!(query(&targets), Err(Error::UnsortedTarget { index: 1024 }));
        targets[1024] = 0.;
        assert_eq!(query(&targets), Err(Error::NonFiniteTarget { index: 2047 }));
        targets[2047] = 0.;
        assert_eq!(query(&targets), Err(Error::NonFiniteTarget { index: 2048 }));
        targets[2048] = 0.;
        targets[2064] = f64::NAN;
        assert_eq!(query(&targets), Err(Error::NonFiniteTarget { index: 2064 }));
        assert_eq!(reads, 0);
    }

    #[test]
    fn ordered_targets_share_a_scan_and_keep_source_rows() -> Result<(), Error> {
        let rows = [
            None,
            Some(2.),
            Some(2.),
            Some(1.),
            None,
            Some(5.),
            Some(f64::NAN),
        ];
        let mut reads = 0;
        let hits = first_reaches_by(&rows, &[1., 2., 2., 3., 4., 5.], |row| {
            reads += 1;
            *row
        })?;
        assert_eq!(reads, 6);
        assert_eq!(
            hits,
            [
                Some(Hit::InitialAbove { index: 1 }),
                Some(Hit::Exact { index: 1 }),
                Some(Hit::Exact { index: 1 }),
                Some(Hit::Between {
                    before: 3,
                    after: 5,
                    fraction: 0.5
                }),
                Some(Hit::Between {
                    before: 3,
                    after: 5,
                    fraction: 0.75
                }),
                Some(Hit::Exact { index: 5 })
            ]
        );
        let hit = hits[3].ok_or(Error::InvalidBracket)?;
        // 时刻为秒，温度为 K。共享相同区间，未采集的第四号行不参与计算。
        assert_eq!(hit.interpolate(&[0., 1., 2., 3., 4., 7.])?, 5.);
        assert_eq!(hit.interpolate(&[0., 0., 0., 300., f64::NAN, 400.])?, 350.);
        assert_eq!(first_reach_by(&rows, 3., |r| *r)?, Some(hit));
        Ok(())
    }

    #[test]
    fn missing_suffix_follows_all_hits_in_the_same_interval() -> Result<(), Error> {
        let rows = [Some(-1.), None, Some(1.), Some(0.)];
        let targets = [-2., -1., 0., 0., 1., 2., 2., 3.];
        let hits = first_reaches_by(&rows, &targets, |row| *row)?;
        assert_eq!(hits.len(), targets.len());
        for (hit, target) in hits.into_iter().zip(targets) {
            assert_eq!(hit, first_reach_by(&rows, target, |row| *row)?);
        }
        assert_eq!(
            first_reaches_by(&rows, &[0., 1., f64::NAN], |_| Some(f64::NAN)),
            Err(Error::NonFiniteTarget { index: 2 })
        );
        Ok(())
    }

    #[test]
    fn unobserved_and_invalid_inputs_are_distinct() -> Result<(), Error> {
        assert_eq!(first_reach_by(&[None], 0., |r| *r)?, None);
        assert_eq!(
            first_reaches_by(&[2.], &[2., 3.], |&x| Some(x))?,
            [Some(Hit::Exact { index: 0 }), None]
        );
        let rows = [f64::NAN];
        assert!(first_reaches_by(&rows, &[], |&x| Some(x))?.is_empty());
        assert_eq!(
            first_reaches_by(&rows, &[2., 1.], |&x| Some(x)),
            Err(Error::UnsortedTarget { index: 1 })
        );
        assert_eq!(
            first_reach_by(&rows, f64::INFINITY, |&x| Some(x)),
            Err(Error::NonFiniteTarget { index: 0 })
        );
        assert_eq!(
            first_reach_by(&rows, 0., |&x| Some(x)),
            Err(Error::NonFiniteSample { index: 0 })
        );
        Ok(())
    }

    #[test]
    fn interpolation_checks_bounds_and_handles_large_spans() -> Result<(), Error> {
        let values = [-f64::MAX, f64::MAX];
        let hit = first_reach_by(&values, 0., |&x| Some(x))?.ok_or(Error::InvalidBracket)?;
        assert_eq!(hit.interpolate(&values)?, 0.);
        assert_eq!(hit.interpolate(&[-1e16, 1e16 + 2.])?, 1.);
        let quarter = Hit::Between {
            before: 0,
            after: 1,
            fraction: 0.25,
        };
        assert_eq!(
            quarter.interpolate(&values)?,
            f64::MAX * 0.25 - f64::MAX * 0.75
        );
        assert_eq!(hit.interpolate(&[f64::MAX; 2])?, f64::MAX);
        assert_eq!(
            hit.interpolate(&[1.]),
            Err(Error::MissingValue { index: 1 })
        );
        assert_eq!(
            hit.interpolate(&[1., f64::NAN]),
            Err(Error::NonFiniteValue { index: 1 })
        );
        let invalid = Hit::Between {
            before: 0,
            after: 1,
            fraction: f64::NAN,
        };
        assert_eq!(invalid.interpolate(&values), Err(Error::InvalidBracket));
        assert_eq!(
            Hit::InitialAbove { index: 0 }.interpolate(&values)?,
            -f64::MAX
        );
        assert_eq!(Hit::Exact { index: 1 }.interpolate(&values)?, f64::MAX);
        Ok(())
    }
}
