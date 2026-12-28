//! 线性四面体的几何与质量分析，以及三角曲面的拓扑和场值计算。坐标须使用统一单位和右手坐标系。
//! 除明确接受任意绕向的体积接口外，四面体节点按正有向体积排列。所有输入索引及返回的来源编号均从零开始。
//!
//! ```rust
//! use cae_mesh::{boundary::boundary_faces, quality::tet_quality, section::section_tet_mesh};
//! let nodes = [[0.,0.,0.], [1.,0.,0.], [0.,1.,0.], [0.,0.,1.]];
//! let cells = [[0,1,2,3]];
//! let faces = boundary_faces(&nodes, &cells)?;
//! assert_eq!(faces.len(), 4);
//! let weights = cae_mesh::surface::SurfaceWeights::new(&nodes, &faces)?;
//! assert!(weights.mean(&[2.; 4])?.is_some_and(|mean| (mean - 2.).abs() < 1e-14));
//! let seeds = cae_mesh::volume::component_seeds_by(&nodes, &cells, |cell| *cell)?;
//! assert_eq!(seeds[0].centroid, [0.25; 3]);
//! let neighbours = cae_mesh::surface::closed_neighbours(&faces)?;
//! assert!(neighbours.iter().flatten().all(|&face| face < 4));
//! assert_eq!(tet_quality(&nodes, &cells)?.worst_dihedral_element, 0);
//! let cut = section_tet_mesh(&nodes, &cells, [0.,0.,1.], 0.5, || false)?;
//! assert_eq!(cut.triangles[0].source_tetrahedron, 0);
//! # Ok::<(), cae_mesh::MeshError>(())
//! ```

use std::fmt;

// 只有快速 Miri 单测同步缩小分块和夹具，仍跨越并行和取消边界。
const fn workload_size(full: usize, quick: usize) -> usize {
    if cfg!(all(test, miri))
        && matches!(option_env!("YUKI_MIRI_SMALL"), Some(value) if matches!(value.as_bytes(), b"1"))
    {
        quick
    } else {
        full
    }
}

pub mod boundary;
pub mod paths;
pub mod quality;
pub mod section;
pub mod surface;
pub mod volume;

/// 同一坐标系下的三维点或向量。
pub type Point = [f64; 3];
/// 四个节点索引，默认按正向排列。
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
    /// 三角形引用不存在的节点。
    MissingTriangleNode { triangle: usize, node: u32 },
    /// 标量场与对应的节点数或面数不一致。
    FieldLength { expected: usize, actual: usize },
    /// 三角形退化或在拓扑检查中与先前的三角形重复。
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
    /// 指定单元的体积无法用正的有限浮点数表示。
    VolumeNumericRange { cell: usize },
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
            Self::MissingTriangleNode { triangle, node } => {
                write!(f, "triangle {triangle} references missing node {node}")
            }
            Self::FieldLength { expected, actual } => {
                write!(f, "field has {actual} entries, expected {expected}")
            }
            Self::InvalidTriangle { triangle } => {
                write!(
                    f,
                    "triangle {triangle} is degenerate or duplicates an earlier face"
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
            Self::VolumeNumericRange { cell } => {
                write!(f, "volume of tetrahedron {cell} is outside numeric range")
            }
            Self::QualityNumericRange { cell } => {
                write!(f, "quality of tetrahedron {cell} is outside numeric range")
            }
            Self::Cancelled => write!(f, "operation cancelled"),
            Self::WorkerFailed => write!(f, "mesh worker failed"),
        }
    }
}

impl std::error::Error for MeshError {}

mod geometry;
use geometry::*;

// 最后一段在调用线程执行，前面的段并发处理。按原始段序汇集结果。
fn run_blocks<B: Send>(
    mut blocks: impl DoubleEndedIterator<Item = B> + ExactSizeIterator,
    run: impl Fn(B) -> Result<(), MeshError> + Sync,
) -> Result<(), MeshError> {
    let caller = blocks.next_back();
    let run = &run;
    std::thread::scope(|scope| {
        let mut workers = Vec::with_capacity(blocks.len());
        let mut pending = Ok(());
        for block in blocks {
            match std::thread::Builder::new().spawn_scoped(scope, move || run(block)) {
                Ok(worker) => workers.push(worker),
                Err(_) => {
                    pending = Err(MeshError::WorkerFailed);
                    break;
                }
            }
        }
        let caller_result = pending.and_then(|()| caller.map_or(Ok(()), run));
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
