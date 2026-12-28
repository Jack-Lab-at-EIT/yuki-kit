//! 四面体网格与平面的交截结果及算法。

use crate::{MeshError, Point, Tet, cross, dot, norm, sub, validate_cell};
use std::collections::{HashMap, HashSet};

#[cfg(test)]
mod tests;

const PROJECTION_INTERVAL: usize = crate::workload_size(4096, 32);
const SNAP_FACTOR: f64 = 16. * f64::EPSILON;

/// 截面中一个沿请求法向定向的三角形。
#[derive(Debug, Clone, PartialEq)]
pub struct TetSectionTriangle {
    /// 按截面点数组索引的有向三角形顶点。
    pub nodes: [usize; 3],
    /// 产生该三角形的输入四面体索引。
    pub source_tetrahedron: usize,
}

/// 线性四面体网格的平面截面。
#[derive(Debug, Clone, PartialEq)]
pub struct TetSection {
    /// 截面顶点；相邻单元共享网格边交点时只存储一次。
    pub points: Vec<Point>,
    /// 沿 `normal` 定向的截面三角形。
    pub triangles: Vec<TetSectionTriangle>,
    /// 单位化后的请求法向。
    pub normal: Point,
    /// 沿法向投影范围内选取平面的位置，范围为闭区间 `[0, 1]`。
    pub fraction: f64,
}

// 有效单元的边两端不同，重复编号可直接表示节点，无需单独保存枚举标签。
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct PointKey(u32, u32);

#[derive(Clone, Copy)]
struct PolygonPoint {
    key: PointKey,
    position: Point,
}

/// 在网格节点的法向投影区间内选取平面，并计算四面体网格截面。
///
/// `fraction` 为 `0` 或 `1` 时平面经过投影极值。仅由点或边触及的单元不会产生
/// 面片；与整个四面体公共面重合时，同一个三角形只归属于遍历中先遇到的单元。
/// 法向会被单位化，输出三角形统一朝向单位化后的请求法向。取消检查在计算开始、
/// 节点投影每 4096 点、单元遍历每 256 个单元以及正常返回前调用。
///
/// 以全部节点确定截面位置。节点的共面容差为相邻单元中最小投影跨度的
/// 16 倍机器精度，从而避免远处节点放大局部吸附范围。
///
/// # Errors
///
/// 返回 [`MeshError::EmptyMesh`]、[`MeshError::InvalidNormal`]、
/// [`MeshError::InvalidFraction`]、输入几何错误、数值范围错误，或在回调请求取消时
/// 返回 [`MeshError::Cancelled`]。
pub fn section_tet_mesh(
    points: &[Point],
    cells: &[Tet],
    normal: Point,
    fraction: f64,
    cancelled: impl Fn() -> bool,
) -> Result<TetSection, MeshError> {
    section_tet_mesh_by(points, cells, normal, fraction, cancelled, |cell| *cell)
}

/// 借用带标签的单元切片计算截面。验证遍历访问全部单元，求交遍历仅访问可能相交的单元。
/// `nodes` 须为同一单元返回相同索引。
///
/// # Errors
/// 输入、数值与取消错误同 [section_tet_mesh]。
pub fn section_tet_mesh_by<T>(
    points: &[Point],
    cells: &[T],
    normal: Point,
    fraction: f64,
    cancelled: impl Fn() -> bool,
    nodes: impl Fn(&T) -> Tet,
) -> Result<TetSection, MeshError> {
    // 只有节点数足够时才尝试证明单元独立，避免在连通网格的扫描中逐项判断。
    if cells.len() <= points.len() / 4 {
        section_impl::<true, _>(points, cells, normal, fraction, cancelled, nodes)
    } else {
        section_impl::<false, _>(points, cells, normal, fraction, cancelled, nodes)
    }
}

fn section_impl<const CHECK_SHARING: bool, T>(
    points: &[Point],
    cells: &[T],
    normal: Point,
    fraction: f64,
    cancelled: impl Fn() -> bool,
    nodes: impl Fn(&T) -> Tet,
) -> Result<TetSection, MeshError> {
    let normal = normalize(normal)?;
    if !fraction.is_finite() || !(0.0..=1.0).contains(&fraction) {
        return Err(MeshError::InvalidFraction);
    }
    if points.is_empty() || cells.is_empty() {
        return Err(MeshError::EmptyMesh);
    }
    if cancelled() {
        return Err(MeshError::Cancelled);
    }

    let (mut distances, snap_bound) = plane_distances(points, normal, fraction, &cancelled)?;
    // 每单元一位。只排除完全位于容差带同侧的单元，吸附不会把它们移到平面上。
    // 逐块写入，零大小记录的切片长度可能远大于可分配的空间。
    let mut candidates = Vec::new();
    let mut crossing = 0usize;
    // 只有容差带内或跨过平面的单元可能输出交点。遇到重复节点就对整次求交启用全局去重。
    let mut independent = CHECK_SHARING;
    let mut seen = if independent {
        vec![0u64; points.len().div_ceil(64)]
    } else {
        Vec::new()
    };
    // 节点只在所有邻接单元的容差内才共面。任一单元超限即置位。
    let mut outside = if snap_bound > 0. {
        vec![0u64; points.len().div_ceil(64)]
    } else {
        Vec::new()
    };
    for (block, chunk) in cells.chunks(64).enumerate() {
        if block.is_multiple_of(4) && cancelled() {
            return Err(MeshError::Cancelled);
        }
        let mut mask = 0u64;
        for (bit, item) in chunk.iter().enumerate() {
            let index = block * 64 + bit;
            let cell = nodes(item);
            validate_cell(points, cell, index)?;
            let d = cell.map(|i| distances[i as usize]);
            let high = d.into_iter().fold(f64::NEG_INFINITY, f64::max);
            let low = d.into_iter().fold(f64::INFINITY, f64::min);
            let span = high - low;
            if !span.is_finite() || (span == 0. && d[0] == 0.) {
                return Err(MeshError::NumericRange);
            }
            if low > snap_bound || high < -snap_bound {
                continue;
            }
            mask |= 1u64 << bit;
            if independent {
                for node in cell {
                    let word = &mut seen[node as usize / 64];
                    let bit = 1u64 << (node % 64);
                    if *word & bit != 0 {
                        independent = false;
                        break;
                    }
                    *word |= bit;
                }
            }
            // 没有非零距离需要吸附时，跳过节点标记。
            if snap_bound == 0. {
                crossing += usize::from(low < 0. && high > 0.);
                continue;
            }
            let threshold = span * SNAP_FACTOR;
            crossing += usize::from(low < -threshold && high > threshold);
            for (node, offset) in cell.into_iter().zip(d) {
                let n = node as usize;
                if offset.abs() > threshold {
                    outside[n / 64] |= 1u64 << (n % 64);
                }
            }
        }
        candidates.push(mask);
    }
    drop(seen);
    for (chunk, mask) in distances.chunks_mut(64).zip(outside) {
        if mask != u64::MAX {
            for (i, d) in chunk.iter_mut().enumerate() {
                if mask & (1u64 << i) == 0 && d.abs() <= snap_bound {
                    *d = 0.;
                }
            }
        }
    }
    // 严格穿过平面的单元通常产生一到两个三角形。用节点数限制预留，
    // 避免相邻单元大量共享交点时按每个单元三个独立点分配。
    let crossing = crossing.min(points.len());
    let reserve = crossing.saturating_mul(3).min(points.len());
    let mut section = TetSection {
        points: Vec::with_capacity(reserve),
        triangles: Vec::with_capacity(crossing),
        normal,
        fraction,
    };
    let mut point_ids = HashMap::with_capacity(if independent { 0 } else { reserve });
    let mut triangles = HashSet::with_capacity(if independent { 0 } else { crossing });

    // 平面与单元至多交于四点，所有候选单元复用同一缓冲区。
    let mut polygon = Vec::with_capacity(4);
    // 每四个字仍检查一次取消，包括连续空块。由低位到高位保留首次来源。
    for (block, mut mask) in candidates.into_iter().enumerate() {
        if block.is_multiple_of(4) && cancelled() {
            return Err(MeshError::Cancelled);
        }
        while mask != 0 {
            let source_tetrahedron = block * 64 + mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let item = &cells[source_tetrahedron];
            // 外部访问器可能具有内部状态，第二次读取仍需防止越界。
            let cell = nodes(item);
            let offset = |node: u32| {
                distances
                    .get(node as usize)
                    .copied()
                    .ok_or(MeshError::MissingNode {
                        cell: source_tetrahedron,
                        node,
                    })
            };
            let [a, b, c, d] = cell;
            let offsets = [offset(a)?, offset(b)?, offset(c)?, offset(d)?];
            let vertices = cell.map(|node| points[node as usize]);
            intersect_tet(cell, offsets, vertices, &mut polygon)?;
            if polygon.len() < 3 {
                continue;
            }
            if polygon.len() == 4 {
                order_quad(&mut polygon)?;
            }
            let mut local_ids = [None; 4];
            for (i, pair) in polygon[1..].windows(2).enumerate() {
                let [first, second, third] = [polygon[0], pair[0], pair[1]];
                let orientation =
                    triangle_orientation(first.position, second.position, third.position, normal)?;
                if orientation == 0.0 {
                    continue;
                }
                // 四边形的两片共用对角线。按首个有效三角形的访问次序编号。
                let mut nodes = if independent {
                    [0, i + 1, i + 2].map(|j| {
                        *local_ids[j].get_or_insert_with(|| {
                            section.points.push(polygon[j].position);
                            section.points.len() - 1
                        })
                    })
                } else {
                    [first, second, third].map(|point| {
                        *point_ids.entry(point.key).or_insert_with(|| {
                            let id = section.points.len();
                            section.points.push(point.position);
                            id
                        })
                    })
                };
                if !independent {
                    let mut key = nodes;
                    key.sort_unstable();
                    if !triangles.insert(key) {
                        continue;
                    }
                }
                if orientation < 0.0 {
                    nodes.swap(1, 2);
                }
                section.triangles.push(TetSectionTriangle {
                    nodes,
                    source_tetrahedron,
                });
            }
        }
    }
    if cancelled() {
        return Err(MeshError::Cancelled);
    }
    Ok(section)
}

fn normalize(normal: Point) -> Result<Point, MeshError> {
    if !normal.iter().all(|value| value.is_finite()) {
        return Err(MeshError::InvalidNormal);
    }
    let scale = crate::largest(normal);
    if scale == 0.0 {
        return Err(MeshError::InvalidNormal);
    }
    let scaled = normal.map(|value| value / scale);
    let length = norm(scaled);
    if !length.is_finite() || length == 0.0 {
        return Err(MeshError::InvalidNormal);
    }
    Ok(scaled.map(|value| value / length))
}

// 斜切时，沿平面的巨大位移可能在坐标相减时抹去局部距离。
// 投影项相消时将差值和乘积的舍入余量一起累加，极值比较和求距使用同一规则。
fn projection_delta(point: Point, origin: Point, normal: Point) -> f64 {
    let delta = sub(point, origin);
    let projected = dot(delta, normal);
    let magnitude = dot(delta.map(f64::abs), normal.map(f64::abs));
    if magnitude == 0. || projected.abs() >= magnitude * 0.25 {
        return projected;
    }
    let mut parts = [0.; 12];
    let mut len = 0;
    for i in 0..3 {
        let (difference, tail) = two_sum(point[i], -origin[i]);
        for value in [difference, tail] {
            let term = value * normal[i];
            len = crate::add_component(&mut parts, len, value.mul_add(normal[i], -term));
            len = crate::add_component(&mut parts, len, term);
        }
    }
    parts[..len].iter().sum()
}

fn plane_distances(
    points: &[Point],
    normal: Point,
    fraction: f64,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Vec<f64>, f64), MeshError> {
    // 轴向截面只需比较对应坐标，仍须校验所有分量。
    let axis = match normal {
        [_, 0., 0.] => Some(0),
        [0., _, 0.] => Some(1),
        [0., 0., _] => Some(2),
        _ => None,
    };
    let mut low = points[0];
    let mut high = points[0];
    for (node, &point) in points.iter().enumerate() {
        if node.is_multiple_of(PROJECTION_INTERVAL) && cancelled() {
            return Err(MeshError::Cancelled);
        }
        if !point.iter().all(|value| value.is_finite()) {
            return Err(MeshError::NonFinitePoint { node });
        }
        if let Some(i) = axis {
            if point[i] < low[i] {
                low = point;
            }
            if point[i] > high[i] {
                high = point;
            }
            continue;
        }
        let below = projection_delta(point, low, normal);
        let above = projection_delta(point, high, normal);
        if !below.is_finite() || !above.is_finite() {
            return Err(MeshError::NumericRange);
        }
        if below < 0. {
            low = point;
        }
        if above > 0. {
            high = point;
        }
    }
    if axis.is_some_and(|i| normal[i] < 0.) {
        std::mem::swap(&mut low, &mut high);
    }
    let extent = axis.map_or_else(
        || projection_delta(high, low, normal),
        |i| (high[i] - low[i]).abs(),
    );
    if !extent.is_finite() || extent <= 0.0 {
        return Err(MeshError::NumericRange);
    }
    // 先沿极值点连线定位截面，再以此为原点。先从极值投影再减去长距离，
    // 会抹掉内部截面附近的小单元。余量保留大坐标下不足一个 ULP 的位移。
    let mut reference = [0.; 3];
    let mut residual = [0.; 3];
    for i in 0..3 {
        if normal[i] != 0. {
            (reference[i], residual[i]) = plane_coordinate(low[i], high[i], fraction);
        }
    }
    let plane = dot(residual, normal);
    let mut nearest = f64::INFINITY;
    let mut farthest = 0.0_f64;
    let mut distances = Vec::with_capacity(points.len());
    for (node, &point) in points.iter().enumerate() {
        if node.is_multiple_of(PROJECTION_INTERVAL) && cancelled() {
            return Err(MeshError::Cancelled);
        }
        let distance = match axis {
            Some(i) => (point[i] - reference[i]) * normal[i] - plane,
            None => projection_delta(point, reference, normal) - plane,
        };
        if !distance.is_finite() {
            return Err(MeshError::NumericRange);
        }
        let magnitude = distance.abs();
        if magnitude != 0. {
            nearest = nearest.min(magnitude);
            farthest = farthest.max(magnitude);
        }
        distances.push(distance);
    }
    // 所有单元的跨度都不超过最大绝对距离的两倍。最近的非零距离也超出容差上界时，
    // 只有原本距离为零的节点共面，无需位图。上界溢出时仍按单元判定。
    let bound = (farthest + farthest) * SNAP_FACTOR;
    Ok((distances, if nearest <= bound { bound } else { 0. }))
}

fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let total = a + b;
    let rounded = total - a;
    (total, (a - (total - rounded)) + (b - rounded))
}

// TwoSum 保留极值跨度和原点平移的舍入余量。靠近上端时从上端回退，
// 避免在极小比例处求补数。每次截面最多计算三个坐标。
fn plane_coordinate(low: f64, high: f64, fraction: f64) -> (f64, f64) {
    let (start, end, t) = if fraction <= 0.5 {
        (low, high, fraction)
    } else {
        (high, low, 1. - fraction)
    };
    let (span, tail) = two_sum(end, -start);
    let shift = span * t;
    let (origin, error) = two_sum(start, shift);
    two_sum(origin, error + span.mul_add(t, -shift) + tail * t)
}

fn intersect_tet(
    nodes: Tet,
    distances: [f64; 4],
    points: [Point; 4],
    polygon: &mut Vec<PolygonPoint>,
) -> Result<(), MeshError> {
    polygon.clear();
    for (index, node) in nodes.into_iter().enumerate() {
        let offset = distances[index];
        if offset == 0.0 {
            polygon.push(PolygonPoint {
                key: PointKey(node, node),
                position: points[index],
            });
            continue;
        }
        for other in index + 1..4 {
            let other_offset = distances[other];
            if other_offset == 0.0 || offset.is_sign_positive() == other_offset.is_sign_positive() {
                continue;
            }
            let other_node = nodes[other];
            // 从距离截面较近的端点插值，避免求补数时丢失较小的权重。
            // 等距时用节点号打破平局，保证相邻单元的计算方向一致。
            let (a, b, da, db) = if (offset.abs(), node) < (other_offset.abs(), other_node) {
                (
                    points[index],
                    points[other],
                    offset.abs(),
                    other_offset.abs(),
                )
            } else {
                (
                    points[other],
                    points[index],
                    other_offset.abs(),
                    offset.abs(),
                )
            };
            // 两端异号，距离绝对值之和不超过已校验的单元投影跨度。
            let fraction = da / (da + db);
            let position = std::array::from_fn(|i| {
                // 异号大坐标相减时最低位可能先于插值丢失，保留差值余项。
                let (delta, tail) = two_sum(b[i], -a[i]);
                if delta.is_finite() {
                    tail.mul_add(fraction, delta.mul_add(fraction, a[i]))
                } else {
                    // 差值溢出时先等比例缩小端点，再还原交点。
                    let (delta, tail) = two_sum(b[i] * 0.5, -a[i] * 0.5);
                    2. * tail.mul_add(fraction, delta.mul_add(fraction, a[i] * 0.5))
                }
            });
            if !position.iter().all(|value| value.is_finite()) {
                return Err(MeshError::NumericRange);
            }
            polygon.push(PolygonPoint {
                key: PointKey(node.min(other_node), node.max(other_node)),
                position,
            });
        }
    }
    Ok(())
}

// 四边形只会由平面两侧各两个节点产生。对角交点所在的两条边没有公共端点。
// 将对角点置于扇形剖分的第三位，避免极薄截面的极角因舍入相同而交叉排序。
fn order_quad(polygon: &mut [PolygonPoint]) -> Result<(), MeshError> {
    let PointKey(a, b) = polygon[0].key;
    let opposite = polygon
        .iter()
        .position(|point| {
            let PointKey(c, d) = point.key;
            ![a, b].contains(&c) && ![a, b].contains(&d)
        })
        .ok_or(MeshError::NumericRange)?;
    polygon.swap(2, opposite);
    Ok(())
}

// 只需判定方向。分别缩放两条边，避免面积在极端长度下溢为零或溢出。
fn triangle_orientation(a: Point, b: Point, c: Point, normal: Point) -> Result<f64, MeshError> {
    let first = sub(b, a);
    let second = sub(c, a);
    if !first.iter().chain(&second).all(|value| value.is_finite()) {
        return Err(MeshError::NumericRange);
    }
    let first_scale = crate::largest(first);
    let second_scale = crate::largest(second);
    if first_scale == 0.0 || second_scale == 0.0 {
        return Ok(0.0);
    }
    let u = first.map(|value| value / first_scale);
    let v = second.map(|value| value / second_scale);
    let orientation = dot(cross(u, v), normal);
    if orientation == 0.0 {
        // 两条长边几乎平行时，按边缩放可能抹掉短轴分量。
        crate::scaled_orientation([first, second, normal])
    } else if orientation.is_finite() {
        Ok(orientation)
    } else {
        Err(MeshError::NumericRange)
    }
}
