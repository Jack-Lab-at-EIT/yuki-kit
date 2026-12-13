//! 四面体网格与平面的交截结果及算法。

use crate::{MeshError, Point, Tet, cross, dot, norm, sub, validate_cell};
use std::collections::{HashMap, HashSet};

#[cfg(test)]
mod tests;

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

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum PointKey {
    Node(u32),
    Edge(u32, u32),
}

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

/// 借用带标签的单元切片计算截面。两次遍历中 `nodes` 须为同一单元返回相同索引。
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

    let mut distances = plane_distances(points, normal, fraction, &cancelled)?;
    // 节点只在所有邻接单元的容差内才共面。任一单元超限即置位，无需保存最小容差。
    let mut outside = vec![0u64; points.len().div_ceil(64)];
    for (index, item) in cells.iter().enumerate() {
        if index.is_multiple_of(256) && cancelled() {
            return Err(MeshError::Cancelled);
        }
        let cell = nodes(item);
        validate_cell(points, cell, index)?;
        let d = cell.map(|i| distances[i as usize]);
        let span = d.into_iter().fold(f64::NEG_INFINITY, f64::max)
            - d.into_iter().fold(f64::INFINITY, f64::min);
        if !span.is_finite() || (span == 0. && d[0] == 0.) {
            return Err(MeshError::NumericRange);
        }
        let threshold = span * (16. * f64::EPSILON);
        for (node, offset) in cell.into_iter().zip(d) {
            let n = node as usize;
            if offset.abs() > threshold {
                outside[n / 64] |= 1u64 << (n % 64);
            }
        }
    }
    for (chunk, mask) in distances.chunks_mut(64).zip(outside) {
        if mask != u64::MAX {
            for (i, d) in chunk.iter_mut().enumerate() {
                if mask & (1u64 << i) == 0 {
                    *d = 0.;
                }
            }
        }
    }
    let mut section = TetSection {
        points: Vec::new(),
        triangles: Vec::new(),
        normal,
        fraction,
    };
    let mut point_ids = HashMap::new();
    let mut triangles = HashSet::new();

    // 平面与单元至多交于四点，所有候选单元复用同一缓冲区。
    let mut polygon = Vec::with_capacity(4);
    for (source_tetrahedron, item) in cells.iter().enumerate() {
        if source_tetrahedron.is_multiple_of(256) && cancelled() {
            return Err(MeshError::Cancelled);
        }
        // 外部访问器可能具有内部状态，第二次读取仍需防止越界。
        let cell = nodes(item);
        if let Some(node) = cell.into_iter().find(|&node| node as usize >= points.len()) {
            return Err(MeshError::MissingNode {
                cell: source_tetrahedron,
                node,
            });
        }
        let offsets = cell.map(|node| distances[node as usize]);
        if offsets.iter().all(|&d| d > 0.0) || offsets.iter().all(|&d| d < 0.0) {
            continue;
        }

        let vertices = cell.map(|node| points[node as usize]);
        intersect_tet(cell, offsets, vertices, &mut polygon)?;
        if polygon.len() < 3 {
            continue;
        }
        if polygon.len() == 4 {
            order_quad(&mut polygon)?;
        }
        for pair in polygon[1..].windows(2) {
            let [first, second, third] = [polygon[0], pair[0], pair[1]];
            let orientation =
                triangle_orientation(first.position, second.position, third.position, normal)?;
            if orientation == 0.0 {
                continue;
            }
            let mut nodes = [first, second, third].map(|point| {
                *point_ids.entry(point.key).or_insert_with(|| {
                    let id = section.points.len();
                    section.points.push(point.position);
                    id
                })
            });
            let mut key = nodes;
            key.sort_unstable();
            if triangles.insert(key) {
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
    let scale = normal.into_iter().map(f64::abs).fold(0.0, f64::max);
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

fn plane_distances(
    points: &[Point],
    normal: Point,
    fraction: f64,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<f64>, MeshError> {
    // 以离截面较近的极值点作为投影原点，避免大跨度减法抹掉端点附近的小单元。
    let mut low = points[0];
    let mut high = points[0];
    for (node, &point) in points.iter().enumerate() {
        if node.is_multiple_of(4096) && cancelled() {
            return Err(MeshError::Cancelled);
        }
        if !point.iter().all(|value| value.is_finite()) {
            return Err(MeshError::NonFinitePoint { node });
        }
        let below = dot(sub(point, low), normal);
        let above = dot(sub(point, high), normal);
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
    let extent = dot(sub(high, low), normal);
    if !extent.is_finite() || extent <= 0.0 {
        return Err(MeshError::NumericRange);
    }
    let (reference, plane) = if fraction <= 0.5 {
        (low, extent * fraction)
    } else {
        (high, -extent * (1. - fraction))
    };
    let mut distances = Vec::with_capacity(points.len());
    for (node, &point) in points.iter().enumerate() {
        if node.is_multiple_of(4096) && cancelled() {
            return Err(MeshError::Cancelled);
        }
        let distance = dot(sub(point, reference), normal) - plane;
        if !distance.is_finite() {
            return Err(MeshError::NumericRange);
        }
        distances.push(distance);
    }
    Ok(distances)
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
                key: PointKey::Node(node),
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
            // 规范化边方向，使共享网格边的相邻单元计算出相同交点。
            let (a_index, b_index, da, db) = if node < other_node {
                (index, other, offset.abs(), other_offset.abs())
            } else {
                (other, index, other_offset.abs(), offset.abs())
            };
            let scale = da.max(db);
            let a = da / scale;
            let b = db / scale;
            let fraction = a / (a + b);
            let position = std::array::from_fn(|axis| {
                points[a_index][axis] * (1.0 - fraction) + points[b_index][axis] * fraction
            });
            if !position.iter().all(|value| value.is_finite()) {
                return Err(MeshError::NumericRange);
            }
            polygon.push(PolygonPoint {
                key: PointKey::Edge(node.min(other_node), node.max(other_node)),
                position,
            });
        }
    }
    Ok(())
}

// 四边形只会由平面两侧各两个节点产生。对角交点所在的两条边没有公共端点。
// 将对角点置于扇形剖分的第三位，避免极薄截面的极角因舍入相同而交叉排序。
fn order_quad(polygon: &mut [PolygonPoint]) -> Result<(), MeshError> {
    let PointKey::Edge(a, b) = polygon[0].key else {
        return Err(MeshError::NumericRange);
    };
    let opposite = polygon.iter().position(|point| {
        matches!(point.key, PointKey::Edge(c,d) if ![a,b].contains(&c) && ![a,b].contains(&d))
    }).ok_or(MeshError::NumericRange)?;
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
    let first_scale = first.iter().map(|value| value.abs()).fold(0.0, f64::max);
    let second_scale = second.iter().map(|value| value.abs()).fold(0.0, f64::max);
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
