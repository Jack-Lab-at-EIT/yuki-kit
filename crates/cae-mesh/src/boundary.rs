//! 从正向四面体的面入射关系恢复外边界。多个互不相连的区域允许同时出现。

use crate::{Face, MeshError, Point, Tet, validate_cell};
use std::collections::{HashMap, hash_map::Entry};

fn key(mut face: Face) -> Face {
    face.sort_unstable();
    face
}

fn exterior(points: &[Point], cells: &[Tet]) -> Result<HashMap<Face, Option<Face>>, MeshError> {
    if cells.is_empty() {
        return Err(MeshError::EmptyMesh);
    }
    let mut faces = HashMap::new();
    for (index, &cell) in cells.iter().enumerate() {
        validate_cell(points, cell, index)?;
        let [a, b, c, d] = cell;
        for face in [[b, c, d], [a, d, c], [a, b, d], [a, c, b]] {
            match faces.entry(key(face)) {
                Entry::Vacant(entry) => {
                    entry.insert(Some(face));
                }
                Entry::Occupied(mut entry) => {
                    // 已经配对的面保留空槽，第三个入射单元不能把它重新变成外表面。
                    let [x, y, z] = face;
                    if !entry.get().is_some_and(|previous| {
                        [[x, z, y], [z, y, x], [y, x, z]].contains(&previous)
                    }) {
                        return Err(MeshError::InvalidIncidence { face: *entry.key() });
                    }
                    entry.insert(None);
                }
            }
        }
    }
    Ok(faces)
}

/// 提取全部外向三角形，按每个面的无序节点键升序返回。
///
/// # Errors
/// 空网格、非法单元、同向共享面或超过两个单元共享面时返回错误。
pub fn boundary_faces(points: &[Point], cells: &[Tet]) -> Result<Vec<Face>, MeshError> {
    let mut faces: Vec<_> = exterior(points, cells)?.into_values().flatten().collect();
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
    let mut faces = exterior(points, cells)?;
    let mut oriented = Vec::with_capacity(boundary.len());
    for (triangle, &face) in boundary.iter().enumerate() {
        let outward = faces
            .remove(&key(face))
            .flatten()
            .ok_or(MeshError::InvalidBoundary { triangle })?;
        oriented.push(outward);
    }
    if faces.values().any(Option::is_some) {
        return Err(MeshError::IncompleteBoundary);
    }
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
}
