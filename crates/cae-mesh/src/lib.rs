//! 线性四面体的几何与质量分析，以及三角曲面的拓扑分析。坐标须使用统一单位和右手坐标系。
//! 四面体节点按正有向体积排列，所有输入索引及返回的来源编号均从零开始。
//!
//! ```rust
//! use cae_mesh::{boundary::boundary_faces, quality::tet_quality, section::section_tet_mesh};
//! let nodes = [[0.,0.,0.], [1.,0.,0.], [0.,1.,0.], [0.,0.,1.]];
//! let cells = [[0,1,2,3]];
//! let faces = boundary_faces(&nodes, &cells)?;
//! assert_eq!(faces.len(), 4);
//! let neighbours = cae_mesh::surface::closed_neighbours(&faces)?;
//! assert!(neighbours.iter().flatten().all(|&face| face < 4));
//! assert_eq!(tet_quality(&nodes, &cells)?.worst_dihedral_element, 0);
//! let cut = section_tet_mesh(&nodes, &cells, [0.,0.,1.], 0.5, || false)?;
//! assert_eq!(cut.triangles[0].source_tetrahedron, 0);
//! # Ok::<(), cae_mesh::MeshError>(())
//! ```

use std::fmt;

pub mod boundary;
pub mod paths;
pub mod quality;
pub mod section;
pub mod surface;

/// 同一坐标系下的三维点或向量。
pub type Point = [f64; 3];
/// 按正向排列的四个节点索引。
pub type Tet = [u32; 4];
/// 有向三角形的三个节点索引。
pub type Face = [u32; 3];

/// 网格运算拒绝的输入或无法完成的计算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MeshError {
    /// 缺少所需的节点、四面体或曲面三角形。
    EmptyMesh,
    /// 节点坐标包含非有限分量。
    NonFinitePoint { node: usize },
    /// 四面体引用了不存在的节点。
    MissingNode { cell: usize, node: u32 },
    /// 单元退化、反向或有重复节点。
    InvalidTet { cell: usize },
    /// 共享面的入射次数或绕序错误。
    InvalidIncidence { face: Face },
    /// 曲面三角形有重复节点，或与先前的三角形重合（按节点编号判断）。
    InvalidTriangle { triangle: usize },
    /// 三个或更多三角形共用同一条边，端点按编号升序排列。
    NonManifoldEdge { edge: [u32; 2] },
    /// 要求闭合时发现只有一个入射面的边，端点按编号升序排列。
    OpenEdge { edge: [u32; 2] },
    /// 给定边界中包含重复面、内部面或未知面。
    InvalidBoundary { triangle: usize },
    /// 给定边界未覆盖所有外表面。
    IncompleteBoundary,
    /// 截面法向不是有限非零向量。
    InvalidNormal,
    /// 截面比例不在闭区间 [0, 1] 内。
    InvalidFraction,
    /// 计算超出可表示的数值范围。
    NumericRange,
    /// 批量质量计算中，指定零基单元的指标超出可表示的数值范围。
    QualityNumericRange { cell: usize },
    /// 调用者请求取消。
    Cancelled,
    /// 无法创建或回收计算线程。
    WorkerFailed,
}

impl fmt::Display for MeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyMesh => write!(f, "mesh is empty"),
            Self::NonFinitePoint { node } => write!(f, "node {node} has non-finite coordinates"),
            Self::MissingNode { cell, node } => {
                write!(f, "tetrahedron {cell} references missing node {node}")
            }
            Self::InvalidTet { cell } => write!(f, "tetrahedron {cell} is degenerate or inverted"),
            Self::InvalidIncidence { face } => write!(f, "inconsistent incidence at face {face:?}"),
            Self::InvalidTriangle { triangle } => {
                write!(
                    f,
                    "triangle {triangle} has repeated nodes or duplicates an earlier face"
                )
            }
            Self::NonManifoldEdge { edge } => {
                write!(f, "more than two triangles share edge {edge:?}")
            }
            Self::OpenEdge { edge } => write!(f, "surface is open at edge {edge:?}"),
            Self::InvalidBoundary { triangle } => write!(
                f,
                "boundary triangle {triangle} is not a unique external face"
            ),
            Self::IncompleteBoundary => write!(f, "missing external faces"),
            Self::InvalidNormal => write!(f, "section normal must be finite and nonzero"),
            Self::InvalidFraction => write!(f, "section fraction must be in [0, 1]"),
            Self::NumericRange => write!(f, "geometry is outside numeric range"),
            Self::QualityNumericRange { cell } => {
                write!(f, "quality of tetrahedron {cell} is outside numeric range")
            }
            Self::Cancelled => write!(f, "operation cancelled"),
            Self::WorkerFailed => write!(f, "mesh worker failed"),
        }
    }
}

impl std::error::Error for MeshError {}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: Point) -> f64 {
    let squared = dot(a, a);
    if squared.is_normal() {
        return squared.sqrt();
    }
    // 极薄单元的面法向仍可表示，但直接平方可能下溢。
    let scale = a.into_iter().map(f64::abs).fold(0.0, f64::max);
    if scale == 0.0 {
        return 0.0;
    }
    let unit = a.map(|x| x / scale);
    scale * dot(unit, unit).sqrt()
}

fn vertices(points: &[Point], cell: Tet, index: usize) -> Result<[Point; 4], MeshError> {
    let mut result = [[0.0; 3]; 4];
    for (slot, node) in result.iter_mut().zip(cell) {
        *slot = *points
            .get(node as usize)
            .ok_or(MeshError::MissingNode { cell: index, node })?;
        if !slot.iter().all(|x| x.is_finite()) {
            return Err(MeshError::NonFinitePoint {
                node: node as usize,
            });
        }
    }
    Ok(result)
}

// 用同一尺度归一化三条边，避免有向体积随长度的三次方溢出。
fn positive_edges([o, a, b, c]: [Point; 4], cell: usize) -> Result<[Point; 3], MeshError> {
    let edges = [sub(a, o), sub(b, o), sub(c, o)];
    let scale = edges.iter().flatten().map(|x| x.abs()).fold(0.0, f64::max);
    if !scale.is_finite() {
        return Err(MeshError::NumericRange);
    }
    if scale == 0.0 {
        return Err(MeshError::InvalidTet { cell });
    }
    let [a, b, c] = edges.map(|edge| edge.map(|x| x / scale));
    let det = dot(a, cross(b, c));
    // 公共尺度除法可能让原本共面或反向的边产生正余量。接近消去时
    // 用原始边判向，区分几何无效与正向体积在质量计算中无法表示。
    if det.abs() <= 256. * f64::EPSILON {
        if scaled_orientation(edges)? <= 0.0 {
            return Err(MeshError::InvalidTet { cell });
        }
        if det <= 0.0 {
            return Err(MeshError::NumericRange);
        }
    } else if det < 0.0 {
        return Err(MeshError::InvalidTet { cell });
    }
    Ok([a, b, c])
}

fn validate_cell(points: &[Point], cell: Tet, index: usize) -> Result<(), MeshError> {
    let [origin, a, b, c] = vertices(points, cell, index)?;
    let edges = [sub(a, origin), sub(b, origin), sub(c, origin)];
    // 重复顶点的行列式在浮点消去后可能残留微小正值。
    if a == b || a == c || b == c || scaled_orientation(edges)? <= 0.0 {
        return Err(MeshError::InvalidTet { cell: index });
    }
    Ok(())
}

fn scaled_orientation(mut edges: [Point; 3]) -> Result<f64, MeshError> {
    // 这里只判断行列式符号。各坐标轴独立按二的幂缩放，避免长轴压低短轴乘积。
    for axis in 0..3 {
        let largest = edges
            .iter()
            .map(|edge| edge[axis].abs())
            .fold(0.0, f64::max);
        if !largest.is_finite() {
            return Err(MeshError::NumericRange);
        }
        let scale =
            f64::from_bits(largest.max(f64::MIN_POSITIVE).to_bits() & f64::INFINITY.to_bits());
        for edge in &mut edges {
            edge[axis] /= scale;
        }
    }
    let [a, b, c] = edges;
    let det = dot(a, cross(b, c));
    // 缩放后各分量绝对值小于 2，六项绝对值之和小于 48。
    // 乘法和加减最多五次舍入，接近消去区间时保留各项的舍入余量。
    if det.abs() > 256. * f64::EPSILON {
        return Ok(det);
    }
    Ok(orientation_residual(a, b, c))
}

// 对缩放后的三条边做浮点展开。这里只取最高非零项的符号，不把它当作体积。
fn orientation_residual(a: Point, b: Point, c: Point) -> f64 {
    // 六个三因子乘积，以融合乘加拆出每次乘法的余项，每个乘积至多四项。
    let mut parts = [0.; 24];
    let mut len = 0;
    for [i, j, k] in [[0, 1, 2], [1, 2, 0], [2, 0, 1]] {
        for (x, y) in [(b[j], c[k]), (-b[k], c[j])] {
            let product = x * y;
            for factor in [x.mul_add(y, -product), product] {
                let term = factor * a[i];
                len = add_component(&mut parts, len, factor.mul_add(a[i], -term));
                len = add_component(&mut parts, len, term);
            }
        }
    }
    parts[len - 1]
}

// TwoSum 将本次求和的低位留在原位，高位继续与下一项相加。
fn add_component(parts: &mut [f64], len: usize, mut sum: f64) -> usize {
    let mut write = 0;
    for read in 0..len {
        let value = parts[read];
        let next = sum + value;
        let rounded = next - sum;
        let low = (sum - (next - rounded)) + (value - rounded);
        if low != 0. {
            parts[write] = low;
            write += 1;
        }
        sum = next;
    }
    if sum != 0. || write == 0 {
        parts[write] = sum;
        write += 1;
    }
    write
}
