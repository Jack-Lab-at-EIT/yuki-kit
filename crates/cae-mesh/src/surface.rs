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

// 槽位只存首个面的局部边编号，命中时回查原始端点。探测次数有界，
// 编号过大或碰撞密集的边使用标准散列表，避免特殊编号造成线性探测退化。
struct EdgeIndex {
    slots: Vec<u32>,
    overflow: HashMap<u64, (u32, u8)>,
}

impl EdgeIndex {
    fn new(count: u32) -> Self {
        let size = count
            .checked_mul(3)
            .and_then(u32::checked_next_power_of_two)
            .unwrap_or(0);
        let mut slots = Vec::new();
        if slots.try_reserve_exact(size as usize).is_ok() {
            slots.resize(size as usize, u32::MAX);
        }
        Self {
            slots,
            overflow: HashMap::new(),
        }
    }

    fn insert(
        &mut self,
        triangles: &[Face],
        key: [u32; 2],
        index: u32,
        side: usize,
    ) -> Option<(u32, usize)> {
        if !self.slots.is_empty() {
            // 取两个端点乘积之和的高位，稀疏编号的低位即使相同也能分散。
            let hash = (u64::from(key[0])
                .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                .wrapping_add(u64::from(key[1]).wrapping_mul(0x85eb_ca77_c2b2_ae63)))
                >> 32;
            let mask = self.slots.len() - 1;
            for offset in 0..8 {
                let slot = &mut self.slots[(hash as usize).wrapping_add(offset) & mask];
                if *slot == u32::MAX {
                    *slot = index * 3 + side as u32;
                    return None;
                }
                let other = *slot / 3;
                let local = (*slot % 3) as usize;
                if edge(triangles[other as usize], local) == key {
                    return Some((other, local));
                }
            }
        }
        // 槽位只写不删，溢出的边再次出现时不会遇到新的空槽。
        let packed = (u64::from(key[0]) << 32) | u64::from(key[1]);
        match self.overflow.entry(packed) {
            Entry::Vacant(entry) => {
                entry.insert((index, side as u8));
                None
            }
            Entry::Occupied(entry) => {
                let &(other, local) = entry.get();
                Some((other, usize::from(local)))
            }
        }
    }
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
    let mut first = EdgeIndex::new(count);
    let mut adjacent = vec![[u32::MAX; 3]; triangles.len()];
    for (index, &nodes) in (0..count).zip(triangles) {
        let triangle = index as usize;
        let [a, b, c] = nodes;
        if a == b || b == c || c == a {
            return Err(MeshError::InvalidTriangle { triangle });
        }
        for side in 0..3 {
            let key = edge(nodes, side);
            if let Some((other, slot)) = first.insert(triangles, key, index, side) {
                let previous = other as usize;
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
    fn overflow_preserves_first_incidence_and_full_node_ids() {
        let triangles = [[2, 3, 4], [0, 1, u32::MAX], [u32::MAX, 1, 7]];
        // 一个全满的探测窗口和无法压缩面号的情况都必须使用后备表。
        for mut first in [
            EdgeIndex {
                slots: vec![0; 8],
                overflow: HashMap::new(),
            },
            EdgeIndex::new(u32::MAX),
        ] {
            let key = [1, u32::MAX];
            assert_eq!(first.insert(&triangles, key, 1, 1), None);
            assert_eq!(first.insert(&triangles, key, 2, 0), Some((1, 1)));
            assert_eq!(first.insert(&triangles, key, 2, 0), Some((1, 1)));
        }
    }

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
