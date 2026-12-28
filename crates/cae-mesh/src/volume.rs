//! 四面体的体积与面连通分量代表点。体积单位是输入长度单位的三次方。

use crate::{
    MeshError, Point, Tet, add_component, binary_scale, cross, direct_determinant, dot,
    indexed_determinant, paths::component_forest, sub, vertices,
};
use std::num::NonZeroUsize;

/// 分量中最大体积四面体的来源和几何信息。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ComponentSeed {
    /// 输入单元切片中的零基编号。
    pub cell: usize,
    /// 所选单元的体积，不是整个分量的体积。
    pub volume: f64,
    /// 所选四面体四个顶点的算术平均值。
    pub centroid: Point,
}

/// 按输入顺序计算单元体积。允许单元携带标签，不检查单元之间的面入射。
///
/// # Errors
/// 空输入、非法节点、退化或反向单元返回错误。数值越界报告原始单元号。
pub fn cell_volumes_by<T>(
    points: &[Point],
    cells: &[T],
    nodes: impl Fn(&T) -> Tet,
) -> Result<Vec<f64>, MeshError> {
    serial_volumes::<false, _>(points, cells, nodes)
}

fn serial_volumes<const ABSOLUTE: bool, T>(
    points: &[Point],
    cells: &[T],
    nodes: impl Fn(&T) -> Tet,
) -> Result<Vec<f64>, MeshError> {
    if cells.is_empty() {
        return Err(MeshError::EmptyMesh);
    }
    let mut volumes = Vec::new();
    volumes
        .try_reserve_exact(cells.len())
        .map_err(|_| MeshError::NumericRange)?;
    for (cell, item) in cells.iter().enumerate() {
        volumes.push(cell_volume::<ABSOLUTE>(points, nodes(item), cell)?);
    }
    Ok(volumes)
}

/// 在指定线程额度内按输入顺序计算体积，额度包含调用线程。
/// 每满 4,096 个单元允许一个线程，不足两个线程时转用 [cell_volumes_by]。
/// 节点访问器须稳定，可能并发访问，也可能在错误位置之后被调用。
///
/// # Errors
/// 几何错误同 [cell_volumes_by]，保留原始单元号。工作线程创建或回收失败返回
/// [MeshError::WorkerFailed]。
pub fn cell_volumes_by_with_threads<T: Sync>(
    points: &[Point],
    cells: &[T],
    nodes: impl Fn(&T) -> Tet + Sync,
    threads: NonZeroUsize,
) -> Result<Vec<f64>, MeshError> {
    volumes_with_threads::<false, _>(points, cells, nodes, threads)
}

/// 按输入顺序计算常规尺度四面体的无向体积，允许正向和反向单元混合。
///
/// 直接以 f64 计算三重积的绝对值再除以六。无缩放或消去补偿，近共面时可能
/// 误判退化或产生较大相对误差。需稳健判向时用 [cell_volumes_by_with_threads]。
/// 线程额度和节点访问器约束与该接口相同。
///
/// # Errors
/// 空输入、非法节点、重复顶点或直接三重积为零时报错。非有限计算结果或
/// 除以六下溢至零返回 [MeshError::VolumeNumericRange]。线程错误同 [cell_volumes_by_with_threads]。
pub fn absolute_cell_volumes_by_with_threads<T: Sync>(
    points: &[Point],
    cells: &[T],
    nodes: impl Fn(&T) -> Tet + Sync,
    threads: NonZeroUsize,
) -> Result<Vec<f64>, MeshError> {
    volumes_with_threads::<true, _>(points, cells, nodes, threads)
}

fn volumes_with_threads<const ABSOLUTE: bool, T: Sync>(
    points: &[Point],
    cells: &[T],
    nodes: impl Fn(&T) -> Tet + Sync,
    threads: NonZeroUsize,
) -> Result<Vec<f64>, MeshError> {
    let workers = volume_threads(cells.len(), threads);
    if workers == 1 {
        return serial_volumes::<ABSOLUTE, _>(points, cells, nodes);
    }
    let mut volumes = Vec::new();
    volumes
        .try_reserve_exact(cells.len())
        .map_err(|_| MeshError::NumericRange)?;
    volumes.resize(cells.len(), 0.);
    let len = cells.len().div_ceil(workers);
    let blocks = cells.chunks(len).zip(volumes.chunks_mut(len)).enumerate();
    crate::run_blocks(blocks, |(block, (input, output))| {
        for (index, (item, value)) in input.iter().zip(output).enumerate() {
            *value = cell_volume::<ABSOLUTE>(points, nodes(item), block * len + index)?;
        }
        Ok(())
    })?;
    Ok(volumes)
}

const CELLS_PER_THREAD: usize = crate::workload_size(4096, 32);

fn volume_threads(cells: usize, budget: NonZeroUsize) -> usize {
    budget.get().min((cells / CELLS_PER_THREAD).max(1))
}

#[cold]
fn volume_input_error(points: &[Point], nodes: Tet, cell: usize) -> Result<f64, MeshError> {
    // 非有限分量一定传递到三重积。仅在失败时按原节点顺序复查。
    let [o, a, b, c] = vertices(points, nodes, cell)?;
    if o == a || o == b || o == c || a == b || a == c || b == c {
        Err(MeshError::InvalidTet { cell })
    } else {
        Err(MeshError::VolumeNumericRange { cell })
    }
}

#[inline(always)]
fn cell_volume<const ABSOLUTE: bool>(
    points: &[Point],
    nodes: Tet,
    cell: usize,
) -> Result<f64, MeshError> {
    let [Some(&o), Some(&a), Some(&b), Some(&c)] = nodes.map(|id| points.get(id as usize)) else {
        return volume_input_error(points, nodes, cell);
    };
    let edges = [sub(a, o), sub(b, o), sub(c, o)];
    if ABSOLUTE {
        let [u, v, w] = edges;
        let det = dot(u, cross(v, w)).abs();
        let value = det / 6.;
        // 前两条或首末两条边相同时，点积消去可能留下非零余量。
        if value > 0. && value.is_finite() && a != b && a != c {
            return Ok(value);
        }
        if det == 0. {
            return Err(MeshError::InvalidTet { cell });
        }
        return volume_input_error(points, nodes, cell);
    }
    // 可靠的直接行列式绝对值大于 2⁻⁹⁴⁴，除以六仍为正规数。
    if let Some(det) = direct_determinant(edges) {
        if det < 0. {
            return Err(MeshError::InvalidTet { cell });
        }
        return Ok(det / 6.);
    }
    // 缩放复用已计算的边。失败时按原节点顺序核对非有限坐标。
    let det = crate::scaled_cell_determinant([a, b, c], edges, cell)
        .or_else(|_| determinant(points, nodes, cell))?;
    restore_volume(det, cell)
}

/// 每个面连通分量选择体积最大的单元，计算值相同保留输入中的首个。
///
/// 输出下标与 [crate::paths::face_components_by] 的分量编号对应。节点访问器须稳定。
/// 极薄或远离原点的单元，其重心可能因浮点舍入落在边界上。
///
/// # Errors
/// 除 [cell_volumes_by] 的错误外，共享面的入射或绕序不一致也返回错误。
pub fn component_seeds_by<T>(
    points: &[Point],
    cells: &[T],
    nodes: impl Fn(&T) -> Tet,
) -> Result<Vec<ComponentSeed>, MeshError> {
    let mut volumes = Vec::new();
    volumes
        .try_reserve_exact(cells.len())
        .map_err(|_| MeshError::NumericRange)?;
    // 配对时复用定向判定的行列式。体积还原溢出延迟到拓扑检查结束后报告。
    let mut overflow = None;
    let forest = component_forest(points, cells, &nodes, |points, tet, cell| {
        let det = determinant(points, tet, cell)?;
        match restore_volume(det, cell) {
            Ok(v) => volumes.push(v),
            Err(err) => {
                overflow.get_or_insert(err);
            }
        }
        Ok(())
    })?;
    if let Some(err) = overflow {
        return Err(err);
    }
    let mut winners = Vec::<usize>::new();
    winners
        .try_reserve_exact(forest.count)
        .map_err(|_| MeshError::NumericRange)?;
    for (cell, label) in forest.labels().enumerate() {
        if label == winners.len() {
            winners.push(cell);
        } else if volumes[cell] > volumes[winners[label]] {
            winners[label] = cell;
        }
    }
    winners
        .into_iter()
        .map(|cell| {
            Ok(ComponentSeed {
                cell,
                volume: volumes[cell],
                centroid: centroid(vertices(points, nodes(&cells[cell]), cell)?),
            })
        })
        .collect()
}

fn determinant(points: &[Point], nodes: Tet, cell: usize) -> Result<(f64, i32), MeshError> {
    indexed_determinant(points, nodes, cell).map_err(|err| match err {
        MeshError::NumericRange => MeshError::VolumeNumericRange { cell },
        other => other,
    })
}

fn restore_volume((mut det, mut exponent): (f64, i32), cell: usize) -> Result<f64, MeshError> {
    // 无需还原尺度且有限行列式除以六仍为正规数时，省去按二次幂缩放。
    if exponent == 0 && det >= 8. * f64::MIN_POSITIVE && det.is_finite() {
        return Ok(det / 6.);
    }
    // 将尺度拆成可表示的二次幂。先放大极小行列式，避免先除以六损失低位。
    if det < 8. * f64::MIN_POSITIVE {
        det *= binary_scale(54);
        exponent -= 54;
    }
    let value = crate::rescale(det / 6., exponent);
    if value > 0. && value.is_finite() {
        Ok(value)
    } else {
        Err(MeshError::VolumeNumericRange { cell })
    }
}

fn centroid(corners: [Point; 4]) -> Point {
    // 补偿异号坐标相消，只有直接求和可能溢出时才先除以四。
    std::array::from_fn(|axis| {
        let scale = if corners.iter().any(|v| v[axis].abs() > f64::MAX / 4.) {
            0.25
        } else {
            1.
        };
        let mut parts = [0.; 4];
        let mut len = 0;
        for point in corners {
            len = add_component(&mut parts, len, point[axis] * scale);
        }
        parts[..len].iter().sum::<f64>() / (4. * scale)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: Tet = [0, 1, 2, 3];
    fn axes(x: f64, y: f64, z: f64) -> [Point; 4] {
        [[0.; 3], [x, 0., 0.], [0., y, 0.], [0., 0., z]]
    }

    #[test]
    fn nonfinite_vertices_keep_node_order_even_when_an_index_is_missing() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for node in 0..4 {
                for axis in 0..3 {
                    let mut points = [[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
                    points[node][axis] = bad;
                    let check = |tet| cell_volumes_by(&points, &[tet], |t| *t);
                    let mut tet = [0, 1, 2, 3];
                    let error = Err(MeshError::NonFinitePoint { node });
                    assert_eq!(check(tet), error);
                    if node < 3 {
                        tet[3] = 7;
                        assert_eq!(check(tet), error);
                    }
                    tet[0] = 8;
                    assert_eq!(check(tet), Err(MeshError::MissingNode { cell: 0, node: 8 }));
                }
            }
        }
    }

    #[test]
    fn volume_threads_follow_work_and_budget() {
        if !cfg!(miri) {
            assert_eq!(CELLS_PER_THREAD, 4096);
        }
        assert_eq!(
            volume_threads(2 * CELLS_PER_THREAD - 1, NonZeroUsize::MAX),
            1
        );
        assert_eq!(volume_threads(2 * CELLS_PER_THREAD, NonZeroUsize::MAX), 2);
        assert_eq!(volume_threads(CELLS_PER_THREAD * 17, NonZeroUsize::MAX), 17);
        assert_eq!(volume_threads(usize::MAX, NonZeroUsize::MIN), 1);
        assert_eq!(
            volume_threads(usize::MAX, NonZeroUsize::MAX),
            usize::MAX / CELLS_PER_THREAD
        );
    }

    #[test]
    fn parallel_volumes_keep_cell_order_and_first_error() -> Result<(), MeshError> {
        let points = [
            [0.; 3],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [0., 0., 2.],
        ];
        let mut cells = vec![CELL; 2 * CELLS_PER_THREAD + 1];
        cells[CELLS_PER_THREAD + 1][3] = 4;
        let calculate =
            |cells: &[Tet]| cell_volumes_by_with_threads(&points, cells, |t| *t, NonZeroUsize::MAX);
        assert_eq!(
            calculate(&cells)?,
            cell_volumes_by(&points, &cells, |t| *t)?
        );
        cells[CELLS_PER_THREAD + 4][3] = 5;
        assert_eq!(
            calculate(&cells),
            Err(MeshError::MissingNode {
                cell: CELLS_PER_THREAD + 4,
                node: 5
            })
        );
        cells[17][3] = 6;
        assert_eq!(
            calculate(&cells),
            Err(MeshError::MissingNode { cell: 17, node: 6 })
        );
        assert_eq!(calculate(&[]), Err(MeshError::EmptyMesh));
        Ok(())
    }

    #[test]
    fn absolute_volumes_keep_mixed_order_and_first_error() -> Result<(), MeshError> {
        let mut points = axes(1., 2., 3.).to_vec();
        points.extend([[0., 0., 6.], [f64::NAN; 3]]);
        let mut cells = vec![CELL; 2 * CELLS_PER_THREAD + 1];
        let second = CELLS_PER_THREAD + 1;
        cells[second] = [0, 2, 1, 4];
        let calculate = |cells: &[Tet], threads| {
            absolute_cell_volumes_by_with_threads(&points, cells, |t| *t, threads)
        };
        let mut expected = vec![1.; cells.len()];
        expected[second] = 2.;
        for threads in [NonZeroUsize::MIN, NonZeroUsize::MAX] {
            assert_eq!(calculate(&cells, threads)?, expected);
        }
        let parallel = |cells: &[Tet]| calculate(cells, NonZeroUsize::MAX);
        assert_eq!(parallel(&[]), Err(MeshError::EmptyMesh));
        cells[second] = [0, 2, 3, 4];
        assert_eq!(
            parallel(&cells),
            Err(MeshError::InvalidTet { cell: second })
        );
        cells[1] = [0, 5, 2, 6];
        assert_eq!(parallel(&cells), Err(MeshError::NonFinitePoint { node: 5 }));
        cells[1] = [0, 6, 2, 5];
        assert_eq!(
            parallel(&cells),
            Err(MeshError::MissingNode { cell: 1, node: 6 })
        );
        Ok(())
    }

    #[test]
    fn absolute_volumes_check_coincident_points_and_numeric_range() {
        let calculate = |points: &[Point]| {
            absolute_cell_volumes_by_with_threads(points, &[CELL], |t| *t, NonZeroUsize::MIN)
        };
        // 重合顶点可以有不同编号，三重积舍入后可能非零。
        let a = [0.1, 0.2, 0.3];
        let b = [0.7, 0.8, 0.9];
        for points in [[[0.; 3], a, a, b], [[0.; 3], a, b, a]] {
            assert_eq!(calculate(&points), Err(MeshError::InvalidTet { cell: 0 }));
        }
        for points in [axes(f64::MAX, 2., 1.), axes(f64::from_bits(1), 1., 1.)] {
            assert_eq!(
                calculate(&points),
                Err(MeshError::VolumeNumericRange { cell: 0 })
            );
        }
        for bad in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            assert_eq!(
                calculate(&axes(1., bad, 1.)),
                Err(MeshError::NonFinitePoint { node: 2 })
            );
        }
    }

    #[test]
    fn rescales_before_products_and_division() -> Result<(), MeshError> {
        for points in [axes(1e-300, 1e200, 1e100), axes(1e300, 1e-200, 1e-100)] {
            let v = cell_volumes_by(&points, &[CELL], |t| *t)?;
            assert!((v[0] - 1. / 6.).abs() < f64::EPSILON);
        }
        let large = cell_volumes_by(&axes(f64::MAX, 2., 1.), &[CELL], |t| *t)?;
        assert_eq!(large[0], f64::MAX / 3.);
        let tiny = cell_volumes_by(&axes(f64::from_bits(6), 1., 1.), &[CELL], |t| *t)?;
        assert_eq!(tiny[0], f64::from_bits(1));
        Ok(())
    }

    #[test]
    fn extreme_axis_scales_keep_orientation_and_subnormal_edges() {
        // 右手系，三个轴向边的长度乘积恰为 2⁻⁵¹。
        let points = axes(binary_scale(1023), f64::from_bits(1), 1.);
        assert_eq!(
            cell_volumes_by(&points, &[CELL], |t| *t),
            Ok(vec![binary_scale(-51) / 6.])
        );
        assert_eq!(
            cell_volumes_by(&points, &[CELL, [0, 2, 1, 3]], |t| *t),
            Err(MeshError::InvalidTet { cell: 1 })
        );
    }

    #[test]
    fn near_coplanar_volume_preserves_one_ulp_across_scales() -> Result<(), MeshError> {
        // 行列式为 s³ × EPSILON。缩放和高度差均为二次幂，除以六前可精确表示。
        for shift in [-300, 0, 300] {
            let s = binary_scale(shift);
            let points = [
                [0.; 3],
                [s, 0., 0.],
                [0., s, s],
                [s, s, s.next_up()],
                [s, s, s],
                [s, s, s.next_down()],
            ];
            assert_eq!(
                cell_volumes_by(&points, &[CELL], |t| *t)?,
                [binary_scale(3 * shift - 52) / 6.]
            );
            for node in [4, 5] {
                assert_eq!(
                    cell_volumes_by(&points, &[CELL, [0, 1, 2, node]], |t| *t),
                    Err(MeshError::InvalidTet { cell: 1 })
                );
            }
        }
        Ok(())
    }

    #[test]
    fn unscaled_volume_checks_the_normal_cutoff_and_range() {
        let cutoff = 8. * f64::MIN_POSITIVE;
        for det in [cutoff.next_down(), cutoff, cutoff.next_up(), f64::MAX] {
            assert_eq!(restore_volume((det, 0), 7), Ok(det / 6.));
        }
        for det in [f64::INFINITY, f64::NAN, f64::from_bits(1)] {
            assert_eq!(
                restore_volume((det, 0), 7),
                Err(MeshError::VolumeNumericRange { cell: 7 })
            );
        }
    }

    #[test]
    fn long_shear_does_not_change_volume() -> Result<(), MeshError> {
        // 底面是单位直角三角形，平行于底面的平移不改变高度。
        for exponent in [537, 538, 900, 1023] {
            let shear = binary_scale(exponent);
            let mut points = axes(1., 1., 1.5);
            points[3] = [shear, shear, 1.5];
            assert_eq!(cell_volumes_by(&points, &[CELL], |t| *t)?, [0.25]);
            points[1][0] = binary_scale(-100);
            assert_eq!(
                cell_volumes_by(&points, &[CELL], |t| *t)?,
                [binary_scale(-102)]
            );
        }
        Ok(())
    }

    #[test]
    fn short_component_between_two_large_axes_survives() -> Result<(), MeshError> {
        let big = binary_scale(900);
        let small = binary_scale(-900);
        let points = [[0.; 3], [big, 0., 0.], [big, small, 0.], [0., big, big]];
        assert_eq!(cell_volumes_by(&points, &[CELL], |t| *t)?, [big / 6.]);
        Ok(())
    }

    #[test]
    fn cancelling_large_products_reveal_a_smaller_group() -> Result<(), MeshError> {
        let big = binary_scale(900);
        // 两个 2^1800 项抵消，只剩单位三次积。
        let points = [
            [0.; 3],
            [big, big, 1.],
            [big, big, 0.],
            [0., binary_scale(-900), 1.],
        ];
        assert_eq!(cell_volumes_by(&points, &[CELL], |t| *t)?, [1. / 6.]);
        Ok(())
    }

    #[test]
    fn identifies_the_bad_cell() {
        let points = axes(1., 2., 3.);
        for bad in [[1, 0, 2, 3], [0, 1, 2, 2]] {
            assert_eq!(
                cell_volumes_by(&points, &[CELL, bad], |t| *t),
                Err(MeshError::InvalidTet { cell: 1 })
            );
        }
        assert_eq!(
            cell_volumes_by(&points, &[CELL, [0, 1, 2, 7]], |t| *t),
            Err(MeshError::MissingNode { cell: 1, node: 7 })
        );
        assert_eq!(
            cell_volumes_by(&points, &[] as &[Tet], |t| *t),
            Err(MeshError::EmptyMesh)
        );
        for x in [1e-200, 1e200] {
            assert_eq!(
                cell_volumes_by(&axes(x, x, x), &[CELL], |t| *t),
                Err(MeshError::VolumeNumericRange { cell: 0 })
            );
        }
    }

    #[test]
    fn seed_errors_keep_topology_priority_and_cell_indices() {
        let huge = axes(1e200, 1e200, 1e200);
        assert!(matches!(
            component_seeds_by(&huge, &[CELL, CELL], |c| *c),
            Err(MeshError::InvalidIncidence { .. })
        ));
        let m = f64::MAX;
        let overflow = [[-m, 0., 0.], [m, 0., 0.], [-m, 1., 0.], [-m, 0., 1.]];
        for points in [huge, overflow] {
            assert!(matches!(
                component_seeds_by(&points, &[CELL], |c| *c),
                Err(MeshError::VolumeNumericRange { cell: 0 })
            ));
        }
    }

    #[test]
    fn centroids_keep_small_residuals() {
        assert_eq!(centroid([[1e18; 3], [1.; 3], [-1e18; 3], [3.; 3]]), [1.; 3]);
        assert_eq!(centroid([[f64::MAX; 3]; 4]), [f64::MAX; 3]);
    }
}
