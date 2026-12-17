//! 从正向四面体的面入射关系恢复外边界。多个互不相连的区域允许同时出现。

use crate::{Face, MeshError, Point, Tet, validate_cell};
use std::collections::{HashMap, hash_map::Entry};

fn key(mut face: Face) -> Face {
    face.sort_unstable();
    face
}

/// 四个外向面，顺序与其对顶点一致。
pub fn oriented_faces([a, b, c, d]: Tet) -> [Face; 4] {
    [[b, c, d], [a, d, c], [a, b, d], [a, c, b]]
}

// 用单元号和局部面号编码首个入射位置，空槽表示已经配对。
#[derive(Clone, Copy)]
pub(crate) struct Slot(std::num::NonZeroUsize);

impl Slot {
    pub(crate) fn cell(self) -> usize {
        (self.0.get() - 1) / 4
    }
    pub(crate) fn side(self) -> usize {
        (self.0.get() - 1) % 4
    }
    fn face<T>(self, cells: &[T], nodes: impl Fn(&T) -> Tet) -> Face {
        oriented_faces(nodes(&cells[self.cell()]))[self.side()]
    }
}

// 固定三个节点，散列时无需额外写入切片长度。
#[derive(Hash, PartialEq, Eq)]
struct FaceKey(u32, u32, u32);

impl FaceKey {
    fn new(face: Face) -> Self {
        let [a, b, c] = key(face);
        Self(a, b, c)
    }
}

// 与三个 u32 的面键对齐，64 位宿主每条记录省去 4 字节填充。只按值读写槽位。
#[repr(Rust, packed(4))]
struct Incidence(Option<Slot>);

pub(crate) struct Exterior {
    faces: HashMap<FaceKey, Incidence>,
    count: usize,
}

impl Exterior {
    pub(crate) fn visit<F>(
        mut self,
        boundary: &[F],
        face_nodes: impl Fn(&F) -> Face,
        mut cancelled: impl FnMut() -> bool,
        mut visit: impl FnMut(Slot, Face) -> Result<(), MeshError>,
    ) -> Result<(), MeshError> {
        for (triangle, item) in boundary.iter().enumerate() {
            checkpoint(triangle, &mut cancelled)?;
            let face = face_nodes(item);
            let slot = self
                .faces
                .remove(&FaceKey::new(face))
                .and_then(|entry| entry.0)
                .ok_or(MeshError::InvalidBoundary { triangle })?;
            visit(slot, face)?;
        }
        if self.count != boundary.len() {
            return Err(MeshError::IncompleteBoundary);
        }
        Ok(())
    }
}

pub(crate) const INTERVAL: usize = 4096;

pub(crate) fn checkpoint(
    index: usize,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<(), MeshError> {
    if index.is_multiple_of(INTERVAL) {
        check_cancelled(cancelled)?;
    }
    Ok(())
}

pub(crate) fn check_cancelled(cancelled: &mut impl FnMut() -> bool) -> Result<(), MeshError> {
    if cancelled() {
        return Err(MeshError::Cancelled);
    }
    Ok(())
}

pub(crate) fn pair_faces<T>(
    points: &[Point],
    cells: &[T],
    nodes: impl Fn(&T) -> Tet,
    boundary_len: usize,
    mut cancelled: impl FnMut() -> bool,
    mut connect: impl FnMut(Face, Slot, Slot) -> Result<(), MeshError>,
) -> Result<Exterior, MeshError> {
    if cells.is_empty() {
        return Err(MeshError::EmptyMesh);
    }
    let capacity = cells.len().checked_mul(4).ok_or(MeshError::NumericRange)?;
    // 每个内部面有两次入射。输入边界未校验，预分配最多按全部面均在外部估算。
    let distinct = capacity / 2 + boundary_len.min(capacity) / 2;
    check_cancelled(&mut cancelled)?;
    let mut faces = HashMap::<FaceKey, Incidence>::with_capacity(distinct);
    for (index, item) in cells.iter().enumerate() {
        checkpoint(index, &mut cancelled)?;
        let cell = nodes(item);
        validate_cell(points, cell, index)?;
        for (side, face) in oriented_faces(cell).into_iter().enumerate() {
            let current = Slot(
                std::num::NonZeroUsize::new(index * 4 + side + 1).ok_or(MeshError::NumericRange)?,
            );
            match faces.entry(FaceKey::new(face)) {
                Entry::Vacant(entry) => {
                    entry.insert(Incidence(Some(current)));
                }
                Entry::Occupied(mut entry) => {
                    let error = || MeshError::InvalidIncidence { face: key(face) };
                    let previous = entry.insert(Incidence(None)).0.ok_or_else(error)?;
                    let [x, y, z] = face;
                    if ![[x, z, y], [z, y, x], [y, x, z]].contains(&previous.face(cells, &nodes)) {
                        return Err(error());
                    }
                    connect(face, current, previous)?;
                }
            }
        }
    }
    // 每个不同面计一次，扣除有两次入射的内部面，避免再扫描整张散列表。
    let exterior = faces.len() - (capacity - faces.len());
    Ok(Exterior {
        faces,
        count: exterior,
    })
}

/// 提取全部外向三角形，按每个面的无序节点键升序返回。
///
/// # Errors
/// 空网格、非法单元、同向共享面或超过两个单元共享面时返回错误。
pub fn boundary_faces(points: &[Point], cells: &[Tet]) -> Result<Vec<Face>, MeshError> {
    let exterior = pair_faces(points, cells, |cell| *cell, 0, || false, |_, _, _| Ok(()))?;
    let mut faces = Vec::with_capacity(exterior.count);
    faces.extend(
        exterior
            .faces
            .into_values()
            .filter_map(|entry| entry.0)
            .map(|slot| slot.face(cells, |cell| *cell)),
    );
    faces.sort_unstable_by_key(|face| key(*face));
    Ok(faces)
}

/// 按输入边界顺序返回朝外的三角形，调用方可原样沿用逐面标签。失败不修改输入。
///
/// # Errors
/// 除 [boundary_faces] 的错误外，还拒绝重复、缺失或非外部的边界面。
pub fn orient_boundary(
    points: &[Point],
    cells: &[Tet],
    boundary: &[Face],
) -> Result<Vec<Face>, MeshError> {
    orient_boundary_by(points, cells, boundary, |cell| *cell, |face| *face)
}

/// 直接从带标签的单元和边界记录提取节点，按边界输入顺序返回外向面。
///
/// # Errors
/// 校验与 [orient_boundary] 一致。失败时不返回部分结果。
pub fn orient_boundary_by<T, F>(
    points: &[Point],
    cells: &[T],
    boundary: &[F],
    nodes: impl Fn(&T) -> Tet,
    face_nodes: impl Fn(&F) -> Face,
) -> Result<Vec<Face>, MeshError> {
    let faces = pair_faces(
        points,
        cells,
        &nodes,
        boundary.len(),
        || false,
        |_, _, _| Ok(()),
    )?;
    let mut oriented = Vec::with_capacity(boundary.len());
    faces.visit(
        boundary,
        face_nodes,
        || false,
        |slot, _| {
            oriented.push(slot.face(cells, &nodes));
            Ok(())
        },
    )?;
    Ok(oriented)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cross, dot, sub};

    const POINTS: [Point; 6] = [
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [0., 0., -1.],
        [0., 0., 2.],
    ];
    const CELLS: [Tet; 2] = [[0, 1, 2, 3], [0, 2, 1, 4]];

    #[test]
    fn cancels_internal_face_and_preserves_labels() -> Result<(), MeshError> {
        let mut faces = boundary_faces(&POINTS, &CELLS)?;
        assert_eq!(faces.len(), 6);
        for &face in &faces {
            assert_ne!(key(face), [0, 1, 2]);
            let [a, b, c] = face.map(|i| POINTS[i as usize]);
            let inside = [0.2, 0.2, 0.0];
            assert!(dot(cross(sub(b, a), sub(c, a)), sub(inside, a)) < 0.);
        }
        faces.reverse();
        let reversed: Vec<_> = faces.iter().map(|&[a, b, c]| [b, a, c]).collect();
        assert_eq!(orient_boundary(&POINTS, &CELLS, &reversed)?, faces);
        assert_eq!(
            orient_boundary(&POINTS, &CELLS, &faces[1..]),
            Err(MeshError::IncompleteBoundary)
        );
        faces[1] = faces[0];
        assert_eq!(
            orient_boundary(&POINTS, &CELLS, &faces),
            Err(MeshError::InvalidBoundary { triangle: 1 })
        );
        assert_eq!(
            orient_boundary(&POINTS, &CELLS, &[[0, 1, 2]]),
            Err(MeshError::InvalidBoundary { triangle: 0 })
        );
        Ok(())
    }

    #[test]
    fn rejects_invalid_incidence_and_cells() {
        for cells in [
            &[CELLS[0], [0, 1, 2, 5]][..],
            &[CELLS[0], CELLS[1], [0, 1, 2, 5]],
        ] {
            assert_eq!(
                boundary_faces(&POINTS, cells),
                Err(MeshError::InvalidIncidence { face: [0, 1, 2] })
            );
        }
        assert_eq!(
            boundary_faces(&POINTS, &[[0, 1, 3, 2]]),
            Err(MeshError::InvalidTet { cell: 0 })
        );
        assert_eq!(
            boundary_faces(&POINTS, &[[0, 1, 2, 6]]),
            Err(MeshError::MissingNode { cell: 0, node: 6 })
        );
    }

    #[test]
    fn cancellation_distinguishes_coplanar_points_from_one_ulp_offsets() -> Result<(), MeshError> {
        // 第四点恰好是第二、三点之和。沿 Z 移动一个浮点间距改变有向体积的符号。
        let mut points = [
            [0.; 3],
            [885540., 404058., 794872.],
            [933588., 441101., 42550.],
            [1819128., 845159., 837422.],
        ];
        let cells = [[0, 1, 2, 3]];
        assert_eq!(
            boundary_faces(&points, &cells),
            Err(MeshError::InvalidTet { cell: 0 })
        );
        points[3][2] = 837422_f64.next_up();
        assert_eq!(boundary_faces(&points, &cells)?.len(), 4);
        points[3][2] = 837422_f64.next_down();
        assert_eq!(
            boundary_faces(&points, &cells),
            Err(MeshError::InvalidTet { cell: 0 })
        );
        Ok(())
    }
}
