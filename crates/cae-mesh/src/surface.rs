//! 三角曲面的拓扑和面积加权。邻接只比较节点编号，加权需要坐标。

mod weights;
pub use weights::SurfaceWeights;

use crate::{Face, MeshError};
use std::collections::{HashMap, hash_map::Entry};

fn edge(nodes: Face, side: usize) -> [u32; 2] {
    let a = nodes[side];
    let b = nodes[(side + 1) % 3];
    [a.min(b), a.max(b)]
}

/// 按输入面顺序返回相邻面的零基编号，允许空输入和开放边。
///
/// 槽 `i` 对应从节点 `i` 到节点 `(i + 1) % 3` 的边，无邻面时为 `u32::MAX`。
/// 只共点的面互不相邻。节点号可以不连续，也可以取 `u32::MAX`。
///
/// # Errors
/// 面数超过 `u32::MAX`、面内节点重复、三角面重复或一条边有三个及以上入射面时返回错误。
pub fn neighbours(triangles: &[Face]) -> Result<Vec<[u32; 3]>, MeshError> {
    let count = u32::try_from(triangles.len()).map_err(|_| MeshError::NumericRange)?;
    let mut first = HashMap::with_capacity(triangles.len() + triangles.len() / 2);
    let mut adjacent = vec![[u32::MAX; 3]; triangles.len()];
    for (index, &nodes) in (0..count).zip(triangles) {
        let triangle = index as usize;
        let [a, b, c] = nodes;
        if a == b || b == c || c == a {
            return Err(MeshError::InvalidTriangle { triangle });
        }
        for side in 0..3 {
            let key = edge(nodes, side);
            // 两个端点合成固定宽度键，避免把数组长度也写入散列器。
            let packed = (u64::from(key[0]) << 32) | u64::from(key[1]);
            match first.entry(packed) {
                Entry::Vacant(entry) => {
                    entry.insert((index, side as u8));
                }
                Entry::Occupied(entry) => {
                    let &(other, slot) = entry.get();
                    let previous = other as usize;
                    let slot = usize::from(slot);
                    // 共边两面的对顶点也相同时，三个节点完全相同。
                    if triangles[previous][(slot + 2) % 3] == nodes[(side + 2) % 3] {
                        return Err(MeshError::InvalidTriangle { triangle });
                    }
                    if adjacent[previous][slot] != u32::MAX {
                        return Err(MeshError::NonManifoldEdge { edge: key });
                    }
                    adjacent[previous][slot] = index;
                    adjacent[triangle][side] = other;
                }
            }
        }
    }
    Ok(adjacent)
}

/// 按 [`neighbours`] 的槽位约定返回邻接表，要求每条边恰有两个入射面。
///
/// 允许多个分量，不检查顶点流形性、几何自交或绕序一致性。
///
/// # Errors
/// 除 [`neighbours`] 的错误外，空输入返回 [`MeshError::EmptyMesh`]，
/// 存在开放边时按输入面和槽位顺序报告第一条，端点编号升序排列。
pub fn closed_neighbours(triangles: &[Face]) -> Result<Vec<[u32; 3]>, MeshError> {
    if triangles.is_empty() {
        return Err(MeshError::EmptyMesh);
    }
    let adjacent = neighbours(triangles)?;
    for (&nodes, row) in triangles.iter().zip(&adjacent) {
        if let Some(side) = row.iter().position(|&other| other == u32::MAX) {
            return Err(MeshError::OpenEdge {
                edge: edge(nodes, side),
            });
        }
    }
    Ok(adjacent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_slots_follow_corners_even_with_inconsistent_winding() {
        let absent = u32::MAX;
        let faces = [[7, 5, 3], [3, 7, 11], [5, 7, u32::MAX], [3, 4, 6]];
        assert_eq!(
            neighbours(&faces),
            Ok(vec![
                [2, absent, 1],
                [0, absent, absent],
                [0, absent, absent],
                [absent; 3],
            ])
        );
        assert_eq!(
            closed_neighbours(&faces),
            Err(MeshError::OpenEdge { edge: [3, 5] })
        );
    }

    #[test]
    fn closed_tetrahedron_pairs_every_slot() {
        let faces = [[0, 1, 2], [0, 3, 1], [1, 3, 2], [2, 3, 0]];
        assert_eq!(
            closed_neighbours(&faces),
            Ok(vec![[1, 2, 3], [3, 2, 0], [1, 3, 0], [2, 1, 0]])
        );
    }

    #[test]
    fn rejects_repeated_nodes_and_duplicate_faces_in_either_direction() {
        assert_eq!(neighbours(&[]), Ok(Vec::new()));
        assert_eq!(closed_neighbours(&[]), Err(MeshError::EmptyMesh));
        for invalid in [[3, 4, 3], [1, 2, 0], [2, 1, 0]] {
            assert_eq!(
                neighbours(&[[0, 1, 2], invalid]),
                Err(MeshError::InvalidTriangle { triangle: 1 })
            );
        }
    }

    #[test]
    fn third_incidence_is_rejected_before_checking_open_edges() {
        let faces = [[0, 8, 4], [4, 8, 1], [8, 2, 4]];
        let error = Err(MeshError::NonManifoldEdge { edge: [4, 8] });
        assert_eq!(neighbours(&faces), error);
        assert_eq!(closed_neighbours(&faces), error);
    }
}
