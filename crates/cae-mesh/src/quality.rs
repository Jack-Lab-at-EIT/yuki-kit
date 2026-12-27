//! 正向四面体的最小内二面角和归一化半径比。
use crate::{MeshError, Point, Tet, cross, dot, norm, positive_edges, sub, vertices};
use std::num::NonZeroUsize;

/// 单个四面体的无量纲质量指标。角度越小、半径比越大，单元质量越差。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// 最小内二面角，单位为度。
    pub min_dihedral_degrees: f64,
    /// 外接半径除以三倍内切半径，正四面体为 1。
    pub radius_ratio: f64,
}

/// 按零基秩 floor((N - 1) × p) 选取的分位数及极值。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QualityDistribution {
    /// 最小值。
    pub min: f64,
    /// 第 5 百分位。
    pub p05: f64,
    /// 第 50 百分位。
    pub p50: f64,
    /// 第 95 百分位。
    pub p95: f64,
    /// 最大值。
    pub max: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
/// 网格质量分布。最差值并列时保留首个单元的零基编号。
pub struct TetQuality {
    /// 最小内二面角的分布。
    pub min_dihedral_degrees: QualityDistribution,
    /// 半径比的分布。
    pub radius_ratio: QualityDistribution,
    /// 内二面角最小的单元。
    pub worst_dihedral_element: usize,
    /// 半径比最大的单元。
    pub worst_radius_ratio_element: usize,
}

/// 串行计算质量分布。分位数取排序后 floor((N - 1) × p) 的值。
/// 数值不可表示或未能取得有效四面体时返回诊断。
pub fn tet_quality(points: &[Point], cells: &[Tet]) -> Result<TetQuality, MeshError> {
    tet_quality_with_threads(points, cells, NonZeroUsize::MIN)
}

/// 调用方须为所有参与计算的线程预留额度，其中包含调用线程。
pub fn tet_quality_with_threads(
    points: &[Point],
    cells: &[Tet],
    threads: NonZeroUsize,
) -> Result<TetQuality, MeshError> {
    tet_quality_by(points, cells, threads, |cell| *cell)
}

/// 通过调用方提供的单元节点索引计算质量分布，不复制单元数组。
///
/// 单元可携带标签或其他元数据；`nodes` 只需从单元中返回四个节点的零基索引。
/// 分位数取排序后 `floor((N - 1) × p)` 的值，最差值并列时保留首个单元编号。
/// 调用方须为所有参与计算的线程预留额度，其中包含调用线程。
///
/// # Errors
/// 空单元列表、无效节点索引、非有限坐标、反向或退化四面体，以及不可表示的结果均返回诊断。
pub fn tet_quality_by<T: Sync>(
    points: &[Point],
    cells: &[T],
    threads: NonZeroUsize,
    nodes: impl Fn(&T) -> Tet + Sync,
) -> Result<TetQuality, MeshError> {
    let len = cells.len();
    if len == 0 {
        return Err(MeshError::EmptyMesh);
    }
    let mut dihedrals = vec![0.0; len];
    let mut ratios = vec![0.0; len];
    let workers = sample_threads(len, threads.get());
    if workers == 1 {
        fill_samples_by(points, cells, 0, &mut dihedrals, &mut ratios, &nodes)?;
    } else {
        fill_samples_in_parallel_by(points, cells, workers, &mut dihedrals, &mut ratios, &nodes)?;
    }
    Ok(summarize(&mut dihedrals, &mut ratios))
}

// 每个线程至少处理约 512 个单元，调用线程也计入预算。
fn sample_threads(len: usize, budget: usize) -> usize {
    budget.min((len / 512).max(1))
}

// 两组非空样本按同一单元顺序排列，分位数选择会重排样本，须先记录最差编号。
fn summarize(dihedrals: &mut [f64], ratios: &mut [f64]) -> TetQuality {
    let mut worst_dihedral_element = 0;
    let mut worst_radius_ratio_element = 0;
    let mut angle = dihedrals[0];
    let mut ratio = ratios[0];
    let mut uniform = true;
    for (index, (&a, &r)) in dihedrals.iter().zip(ratios.iter()).enumerate().skip(1) {
        uniform &= (a == angle) & (r == ratio);
        if a < angle {
            angle = a;
            worst_dihedral_element = index;
        }
        if r > ratio {
            ratio = r;
            worst_radius_ratio_element = index;
        }
    }
    // 两列指标各自恒定时，跳过两次分位选择。
    let summary = |values: &mut [f64]| {
        if uniform {
            let v = values[0];
            QualityDistribution {
                min: v,
                p05: v,
                p50: v,
                p95: v,
                max: v,
            }
        } else {
            distribution(values)
        }
    };
    TetQuality {
        min_dihedral_degrees: summary(dihedrals),
        radius_ratio: summary(ratios),
        worst_dihedral_element,
        worst_radius_ratio_element,
    }
}

fn fill_samples_in_parallel_by<T: Sync, F: Fn(&T) -> Tet + Sync>(
    points: &[Point],
    cells: &[T],
    threads: usize,
    dihedrals: &mut [f64],
    ratios: &mut [f64],
    nodes: &F,
) -> Result<(), MeshError> {
    let block_len = cells.len().div_ceil(threads);
    let mut blocks = cells
        .chunks(block_len)
        .zip(dihedrals.chunks_mut(block_len))
        .zip(ratios.chunks_mut(block_len))
        .enumerate();
    let caller = blocks.next_back();
    std::thread::scope(|scope| {
        let mut workers = Vec::with_capacity(blocks.len());
        let mut pending = Ok(());
        for (block, ((cells, angles), ratios)) in blocks {
            match std::thread::Builder::new().spawn_scoped(scope, move || {
                fill_samples_by(points, cells, block * block_len, angles, ratios, nodes)
            }) {
                Ok(worker) => workers.push(worker),
                Err(_) => {
                    pending = Err(MeshError::WorkerFailed);
                    break;
                }
            }
        }
        let caller_result = pending.and_then(|()| {
            caller.map_or(Ok(()), |(block, ((cells, angles), ratios))| {
                fill_samples_by(points, cells, block * block_len, angles, ratios, nodes)
            })
        });
        // 按输入次序保留首个错误，并在返回前回收全部已启动的工作线程。
        let mut result = Ok(());
        for worker in workers {
            let completed = worker
                .join()
                .map_err(|_| MeshError::WorkerFailed)
                .and_then(|completed| completed);
            result = result.and(completed);
        }
        result.and(caller_result)
    })
}

fn fill_samples_by<T, F: Fn(&T) -> Tet>(
    nodes: &[[f64; 3]],
    cells: &[T],
    first: usize,
    dihedrals: &mut [f64],
    ratios: &mut [f64],
    node_indices: &F,
) -> Result<(), MeshError> {
    for (offset, ((cell, angle), ratio)) in cells.iter().zip(dihedrals).zip(ratios).enumerate() {
        let index = first + offset;
        let sample = measure(vertices(nodes, node_indices(cell), index)?, index).map_err(
            |error| match error {
                MeshError::NumericRange => MeshError::QualityNumericRange { cell: index },
                other => other,
            },
        )?;
        *angle = sample.min_dihedral_degrees;
        *ratio = sample.radius_ratio;
    }
    Ok(())
}

/// 计算单个四面体的质量，四个点须使用相同单位。
///
/// # Errors
/// 拒绝非有限坐标、反向或退化的四面体，以及不可表示的结果。
pub fn metrics(points: [Point; 4]) -> Result<Metrics, MeshError> {
    for (node, point) in points.iter().enumerate() {
        if !point.iter().all(|x| x.is_finite()) {
            return Err(MeshError::NonFinitePoint { node });
        }
    }
    measure(points, 0)
}

fn measure(points: [Point; 4], cell: usize) -> Result<Metrics, MeshError> {
    let [a, b, c] = positive_edges(points, cell)?;
    let ab = cross(a, b);
    let bc = cross(b, c);
    let ca = cross(c, a);
    let volume6 = dot(a, bc);

    let outward = [
        cross(sub(b, a), sub(c, a)),
        bc.map(|v| -v),
        ca.map(|v| -v),
        ab.map(|v| -v),
    ];
    let doubled_areas = outward.map(norm);
    if doubled_areas.contains(&0.0) {
        return Err(MeshError::NumericRange);
    }
    let normals = std::array::from_fn::<_, 4, _>(|face| {
        outward[face].map(|value| value / doubled_areas[face])
    });
    // 内二面角在 [0, π] 上随余弦递减。为法向归一化和点积的舍入留出余量，
    // 极薄单元的多个余弦可能均舍入为 1，须保留这些候选并用正弦区分。
    let pairs = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];
    let cosines = pairs.map(|(i, j)| -dot(normals[i], normals[j]));
    let best = cosines.into_iter().fold(f64::NEG_INFINITY, f64::max);
    let mut angle = f64::INFINITY;
    for ((i, j), cosine) in pairs.into_iter().zip(cosines) {
        if cosine >= best - 32. * f64::EPSILON {
            let dihedral = norm(cross(normals[i], normals[j]))
                .atan2(cosine)
                .to_degrees();
            angle = angle.min(dihedral);
        }
    }
    let center_numerator = std::array::from_fn(|axis| {
        dot(a, a) * bc[axis] + dot(b, b) * ca[axis] + dot(c, c) * ab[axis]
    });
    let circumradius = norm(center_numerator) / (2.0 * volume6);
    let inradius = volume6 / doubled_areas.iter().sum::<f64>();
    let ratio = circumradius / (3.0 * inradius);
    (angle.is_finite() && angle > 0.0 && ratio.is_finite() && ratio > 0.0)
        .then_some(Metrics {
            min_dihedral_degrees: angle,
            radius_ratio: ratio,
        })
        .ok_or(MeshError::NumericRange)
}

fn distribution(values: &mut [f64]) -> QualityDistribution {
    let last = values.len() - 1;
    let rank = |p| last / 100 * p + last % 100 * p / 100;
    // 中位秩把另外两个分位数限制在各自的分区。小样本的秩可以重合。
    let median_rank = rank(50);
    let (lower, median, upper) = values.select_nth_unstable_by(median_rank, f64::total_cmp);
    let median = *median;
    let (min, p05) = if rank(5) < median_rank {
        let (first, percentile, _) = lower.select_nth_unstable_by(rank(5), f64::total_cmp);
        let percentile = *percentile;
        (first.iter().copied().fold(percentile, f64::min), percentile)
    } else {
        (lower.iter().copied().fold(median, f64::min), median)
    };
    let (p95, max) = if rank(95) > median_rank {
        let (_, percentile, last) =
            upper.select_nth_unstable_by(rank(95) - median_rank - 1, f64::total_cmp);
        let percentile = *percentile;
        (percentile, last.iter().copied().fold(percentile, f64::max))
    } else {
        (median, upper.iter().copied().fold(median, f64::max))
    };
    QualityDistribution {
        min,
        p05,
        p50: median,
        p95,
        max,
    }
}

#[cfg(test)]
mod tests;
