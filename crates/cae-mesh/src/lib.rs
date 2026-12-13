//! 线性四面体的几何、拓扑与质量分析。坐标须使用统一单位和右手坐标系。
//! 四面体节点按正有向体积排列，所有输入索引及返回的来源编号均从零开始。
//!
//! ```rust
//! use cae_mesh::{boundary::boundary_faces, quality::tet_quality, section::section_tet_mesh};
//! let nodes = [[0.,0.,0.], [1.,0.,0.], [0.,1.,0.], [0.,0.,1.]];
//! let cells = [[0,1,2,3]];
//! assert_eq!(boundary_faces(&nodes, &cells)?.len(), 4);
//! assert_eq!(tet_quality(&nodes, &cells)?.worst_dihedral_element, 0);
//! let cut = section_tet_mesh(&nodes, &cells, [0.,0.,1.], 0.5, || false)?;
//! assert_eq!(cut.triangles[0].source_tetrahedron, 0);
//! # Ok::<(), cae_mesh::MeshError>(())
//! ```

use std::fmt;

pub mod boundary;
pub mod quality;
pub mod section;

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
    /// 缺少所需的节点或四面体。
    EmptyMesh,
    /// 节点坐标包含非有限分量。
    NonFinitePoint { node: usize },
    /// 四面体引用了不存在的节点。
    MissingNode { cell: usize, node: u32 },
    /// 单元退化、反向或有重复节点。
    InvalidTet { cell: usize },
    /// 共享面的入射次数或绕序错误。
    InvalidIncidence { face: Face },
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
            Self::InvalidBoundary { triangle } => write!(
                f,
                "boundary triangle {triangle} is not a unique external face"
            ),
            Self::IncompleteBoundary => write!(f, "missing external faces"),
            Self::InvalidNormal => write!(f, "section normal must be finite and nonzero"),
            Self::InvalidFraction => write!(f, "section fraction must be in [0, 1]"),
            Self::NumericRange => write!(f, "geometry is outside numeric range"),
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
    if dot(a, cross(b, c)) <= 0.0 {
        return Err(MeshError::InvalidTet { cell });
    }
    Ok([a, b, c])
}

fn cell_points(points: &[Point], cell: Tet, index: usize) -> Result<[Point; 4], MeshError> {
    let coords = vertices(points, cell, index)?;
    positive_edges(coords, index)?;
    Ok(coords)
}
