//! 从正向四面体的面入射关系恢复外边界。多个互不相连的区域允许同时出现。

use crate::{Face, MeshError, Point, Tet, validate_cell};
use std::collections::{HashMap, hash_map::Entry};

fn key([a, b, c]: Face) -> Face {
    // 先排前两个节点，第三个节点夹到区间内即为中位数。
    let lo = a.min(b);
    let hi = a.max(b);
    [lo.min(c), lo.max(hi.min(c)), hi.max(c)]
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
    faces: Vec<HashMap<FaceKey, Incidence>>,
    node_groups: Vec<u32>,
    count: usize,
}

impl Exterior {
    pub(crate) fn count(&self) -> usize {
        self.count
    }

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
            let key = FaceKey::new(face);
            let slot = self
                .faces
                .get_mut(self.node_groups.get(key.0 as usize).copied().unwrap_or(0) as usize)
                .and_then(|map| map.remove(&key))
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

pub(crate) const INTERVAL: usize = crate::workload_size(4096, 32);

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
    mut validate: impl FnMut(&[Point], Tet, usize) -> Result<(), MeshError>,
    mut connect: impl FnMut(Face, Slot, Slot) -> Result<(), MeshError>,
) -> Result<Exterior, MeshError> {
    if cells.is_empty() {
        return Err(MeshError::EmptyMesh);
    }
    let capacity = cells.len().checked_mul(4).ok_or(MeshError::NumericRange)?;
    // 每个内部面有两次入射。输入边界未校验，预分配最多按全部面均在外部估算。
    let distinct = capacity / 2 + boundary_len.min(capacity) / 2;
    check_cancelled(&mut cancelled)?;
    // 按最小节点首次参与配对的单元段分表。共享面始终落在同一张表内，
    // 节点重新编号不会打散连续单元的全部写入。大量未使用节点时使用单表。
    const GROUP_CELLS: usize = crate::workload_size(3072, 24);
    let requested = cells.len().div_ceil(GROUP_CELLS);
    let groups = if points.len() <= capacity && requested < u32::MAX as usize {
        requested
    } else {
        1
    };
    let mut owners = Vec::new();
    if groups > 1 {
        owners
            .try_reserve_exact(points.len())
            .map_err(|_| MeshError::NumericRange)?;
        for chunk in points.chunks(INTERVAL) {
            check_cancelled(&mut cancelled)?;
            owners.resize(owners.len() + chunk.len(), u32::MAX);
        }
    }
    let mut faces: Vec<HashMap<FaceKey, Incidence>> = Vec::with_capacity(groups);
    let estimate = distinct.div_ceil(groups);
    // 首段没有历史数据。仅当节点数为单元数的两到四倍时
    // 以较多外表面估算首段，最大额外预留限制在一个单元段。
    let first = if (capacity / 2..=capacity).contains(&points.len()) {
        capacity
    } else {
        0
    };
    let mut next_group = 0;
    for (index, item) in cells.iter().enumerate() {
        checkpoint(index, &mut cancelled)?;
        if index == next_group {
            // 后续段参考上一段的不同面数，尾段至多按剩余面数上调。
            let prior = faces
                .last()
                .map_or(first, HashMap::len)
                .min((cells.len() - index).min(GROUP_CELLS) * 4);
            let mut table = HashMap::new();
            table
                .try_reserve(estimate.max(prior))
                .map_err(|_| MeshError::NumericRange)?;
            faces.push(table);
            next_group = if groups == 1 {
                cells.len()
            } else {
                index + GROUP_CELLS
            };
        }
        let cell = nodes(item);
        validate(points, cell, index)?;
        for (side, face) in oriented_faces(cell).into_iter().enumerate() {
            let current = Slot(
                std::num::NonZeroUsize::new(index * 4 + side + 1).ok_or(MeshError::NumericRange)?,
            );
            let face_key = FaceKey::new(face);
            let owner_group = if let Some(owner) = owners.get_mut(face_key.0 as usize) {
                if *owner == u32::MAX {
                    *owner = (index / GROUP_CELLS) as u32;
                }
                *owner as usize
            } else {
                0
            };
            match faces[owner_group].entry(face_key) {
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
    let unique = faces.iter().map(HashMap::len).sum::<usize>();
    let exterior = unique - (capacity - unique);
    Ok(Exterior {
        faces,
        node_groups: owners,
        count: exterior,
    })
}

// 仅独立提取需要掩码，不必保留可供后续任意查找的入射表。
// 以最小节点为链头，环移后的另两个节点同时记录面键和绕序。
fn pair_local<T>(
    points: &[Point],
    cells: &[T],
    nodes: &impl Fn(&T) -> Tet,
    checked: &mut usize,
    masks: &mut [u8],
) -> Result<Option<usize>, MeshError> {
    struct Link {
        edge: [u32; 2],
        slot: u32,
        next: u32,
    }
    // 槽从零开始。总入射数不超过 u32::MAX 时，最大值可标记链尾和已配对槽。
    const NONE: u32 = u32::MAX;
    let capacity = cells.len() * 4;
    if capacity > NONE as usize || points.len() > capacity {
        return Ok(None);
    }
    // 链头总数不超过入射面数。节点密集时按另外两点的对称异或再分桶，
    // 避免节点重编号让同一节点下的大量面反复互查。
    let bits = (capacity / points.len().max(1)).ilog2().min(4);
    let size = points.len() << bits;
    let mut heads = Vec::new();
    let mut links: Vec<Link> = Vec::new();
    if heads.try_reserve_exact(size).is_err() || links.try_reserve_exact(capacity).is_err() {
        return Ok(None);
    }
    heads.resize(size, NONE);
    // 每个入射面允许检查四条记录。最多结转 32768 次，吸收局部拥挤，
    // 同时限制持续碰撞的总成本和长前缀后的额外查找。
    let mut budget = 0_usize;
    let mut count = capacity;
    for (index, item) in cells.iter().enumerate() {
        let cell = nodes(item);
        if index >= *checked {
            validate_cell(points, cell, index)?;
            *checked = index + 1;
        }
        'face: for (side, face) in oriented_faces(cell).into_iter().enumerate() {
            let [a, b, c] = face;
            let (head, edge) = if a < b && a < c {
                (a, [b, c])
            } else if b < c {
                (b, [c, a])
            } else {
                (c, [a, b])
            };
            let bucket = ((edge[0] ^ edge[1]) as usize) & ((1 << bits) - 1);
            let first = &mut heads[((head as usize) << bits) | bucket];
            let mut cursor = *first;
            budget = (budget + 4).min(32768);
            while cursor != NONE {
                if budget == 0 {
                    // 从头重新配对，已校验前缀仍有效。
                    masks.fill(0b1111);
                    return Ok(None);
                }
                budget -= 1;
                let link = &mut links[cursor as usize];
                if link.edge == edge || link.edge == [edge[1], edge[0]] {
                    if link.slot == NONE || link.edge == edge {
                        return Err(MeshError::InvalidIncidence { face: key(face) });
                    }
                    let previous = link.slot as usize;
                    link.slot = NONE;
                    masks[previous / 4] &= !(1 << (previous % 4));
                    masks[index] &= !(1 << side);
                    count -= 2;
                    continue 'face;
                }
                cursor = link.next;
            }
            links.push(Link {
                edge,
                slot: (index * 4 + side) as u32,
                next: *first,
            });
            *first = (links.len() - 1) as u32;
        }
    }
    Ok(Some(count))
}

// 仅一个编号超过此前最大值时，只有其对面可能共享。若该面至少有一个节点
// 在前一单元首次出现，且能反向匹配前一单元，就可以排除更早的入射。
fn adjacent_pair(
    cell: Tet,
    previous: Tet,
    limit: u32,
    earlier: Option<u32>,
) -> Option<(usize, usize)> {
    let side = cell.iter().position(|&id| id > limit)?;
    let face = oriented_faces(cell)[side];
    if earlier.is_some_and(|id| face.iter().all(|&node| node <= id)) {
        return None;
    }
    let [x, y, z] = face;
    let other = oriented_faces(previous)
        .iter()
        .position(|f| [[x, z, y], [z, y, x], [y, x, z]].contains(f))?;
    Some((side, other))
}

// 直接生成调用方需要的记录，按节点键排序的接口无需为来源信息分配空间。
fn collect_exterior<T, F>(
    points: &[Point],
    cells: &[T],
    nodes: impl Fn(&T) -> Tet,
    record: impl Fn(usize, usize, Face) -> F,
) -> Result<Vec<F>, MeshError> {
    if cells.is_empty() {
        return Err(MeshError::EmptyMesh);
    }
    let capacity = cells.len().checked_mul(4).ok_or(MeshError::NumericRange)?;
    let mut masks = Vec::new();
    let mut count = capacity;
    let mut highest = None;
    let mut earlier = None;
    let mut checked = 0;
    for (index, item) in cells.iter().enumerate() {
        let cell = nodes(item);
        // 至少两个新节点时每个面都含新节点，不需要查找。
        if let Some(limit) = highest
            && cell.iter().filter(|&&id| id > limit).count() < 2
        {
            let Some((side, other)) = adjacent_pair(cell, nodes(&cells[index - 1]), limit, earlier)
            else {
                break;
            };
            if masks.is_empty() {
                masks
                    .try_reserve_exact(cells.len())
                    .map_err(|_| MeshError::NumericRange)?;
                masks.resize(cells.len(), 0b1111_u8);
            }
            masks[index - 1] &= !(1 << other);
            masks[index] &= !(1 << side);
            count -= 2;
        }
        validate_cell(points, cell, index)?;
        earlier = highest;
        highest = cell.into_iter().max();
        checked += 1;
    }
    if checked == cells.len() && masks.is_empty() {
        let mut faces = Vec::new();
        faces
            .try_reserve_exact(capacity)
            .map_err(|_| MeshError::NumericRange)?;
        for (index, item) in cells.iter().enumerate() {
            for (side, face) in oriented_faces(nodes(item)).into_iter().enumerate() {
                faces.push(record(index, side, face));
            }
        }
        return Ok(faces);
    }
    if checked < cells.len() {
        // 无法证明时从头配对，沿用单元校验结果，清空前缀的配对标记。
        masks.clear();
        masks
            .try_reserve_exact(cells.len())
            .map_err(|_| MeshError::NumericRange)?;
        masks.resize(cells.len(), 0b1111_u8);
        count = if let Some(count) = pair_local(points, cells, &nodes, &mut checked, &mut masks)? {
            count
        } else {
            pair_faces(
                points,
                cells,
                &nodes,
                0,
                || false,
                |points, cell, index| {
                    if index < checked {
                        Ok(())
                    } else {
                        validate_cell(points, cell, index)
                    }
                },
                |_, a, b| {
                    for slot in [a, b] {
                        masks[slot.cell()] &= !(1 << slot.side());
                    }
                    Ok(())
                },
            )?
            .count()
        };
    }
    let mut faces = Vec::with_capacity(count);
    for (cell, mask) in masks.into_iter().enumerate() {
        if mask == 0 {
            continue;
        }
        for (side, face) in oriented_faces(nodes(&cells[cell])).into_iter().enumerate() {
            if mask & (1 << side) != 0 {
                faces.push(record(cell, side, face));
            }
        }
    }
    Ok(faces)
}

/// 外向三角形及其在四面体网格中的唯一来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoundaryFace {
    /// 按 [oriented_faces] 排列的节点索引。
    pub nodes: Face,
    /// 输入单元切片中的零基位置。
    pub cell: usize,
    /// 局部面号，等于对顶点在单元四个节点中的零基位置。
    pub side: usize,
}

/// 从带标签的单元提取外向面，按单元号、局部面号依次升序返回。
///
/// `nodes` 可能多次访问同一单元，须返回一致的节点排列。
/// 调用方可按来源读取标签。仅需按节点键排序的三角形时使用 [boundary_faces]。
///
/// # Errors
/// 校验与 [boundary_faces] 一致，失败时不返回部分结果。
pub fn boundary_faces_by<T>(
    points: &[Point],
    cells: &[T],
    nodes: impl Fn(&T) -> Tet,
) -> Result<Vec<BoundaryFace>, MeshError> {
    collect_exterior(points, cells, nodes, |cell, side, nodes| BoundaryFace {
        nodes,
        cell,
        side,
    })
}

/// 提取全部外向三角形，按每个面的无序节点键升序返回。
///
/// # Errors
/// 空网格、非法单元、同向共享面或超过两个单元共享面时返回错误。
pub fn boundary_faces(points: &[Point], cells: &[Tet]) -> Result<Vec<Face>, MeshError> {
    let mut faces = collect_exterior(points, cells, |cell| *cell, |_, _, face| face)?;
    // 先比较最小节点，仅在相同时计算完整面键。
    faces.sort_unstable_by(|a, b| {
        let first_a = a[0].min(a[1]).min(a[2]);
        let first_b = b[0].min(b[1]).min(b[2]);
        first_a.cmp(&first_b).then_with(|| key(*a).cmp(&key(*b)))
    });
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
        validate_cell,
        |_, _, _| Ok(()),
    )?;
    let mut oriented = Vec::with_capacity(boundary.len().min(faces.count()));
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
    fn face_keys_match_sorted_ids_for_all_windings_and_ties() {
        // 配对后还会按输入边界查表，查表时节点可重复或越界。
        let ids = [0, 1, u32::MAX - 1, u32::MAX];
        for a in ids {
            for b in ids {
                for c in ids {
                    let mut expected = [a, b, c];
                    expected.sort_unstable();
                    assert_eq!(key([a, b, c]), expected);
                }
            }
        }
    }

    #[test]
    fn oversized_boundary_reports_the_first_duplicate() {
        let repeated = vec![(); usize::MAX];
        assert_eq!(
            orient_boundary_by(&POINTS, &CELLS[..1], &repeated, |cell| *cell, |_| [1, 2, 3]),
            Err(MeshError::InvalidBoundary { triangle: 1 })
        );
    }

    #[test]
    fn new_node_pairs_allow_shared_edges_but_a_late_face_still_pairs() -> Result<(), MeshError> {
        // 第二个单元只共享 x 轴上的边，第三个单元与首个单元共享底面。
        let mut points = POINTS.to_vec();
        points.extend([[0., -1., 0.], [0., 0., -1.]]);
        let cells = [CELLS[0], [0, 1, 6, 7], CELLS[1]];
        let separate = boundary_faces_by(&points, &cells[..2], |c| *c)?;
        assert_eq!(separate.len(), 8);
        for (index, face) in separate.iter().enumerate() {
            assert_eq!((face.cell, face.side), (index / 4, index % 4));
            assert_eq!(face.nodes, oriented_faces(cells[face.cell])[face.side]);
        }
        let paired = boundary_faces_by(&points, &cells, |c| *c)?;
        assert_eq!(paired.len(), 10);
        assert!(paired.iter().all(|f| f.cell == 1 || f.side != 3));
        assert_eq!(
            boundary_faces(&points, &[cells[0], cells[1], cells[0]]),
            Err(MeshError::InvalidIncidence { face: [1, 2, 3] })
        );
        assert_eq!(
            boundary_faces(&points, &[cells[0], [0, 1, 7, 6]]),
            Err(MeshError::InvalidTet { cell: 1 })
        );
        Ok(())
    }

    #[test]
    fn adjacent_pairs_clear_both_shared_sides_of_the_middle_cell() -> Result<(), MeshError> {
        let mut points = POINTS.to_vec();
        points.push(POINTS[5]);
        points[5] = [-1., 0., 0.];
        let cells = [CELLS[0], CELLS[1], [0, 2, 4, 5]];
        let faces = boundary_faces_by(&points, &cells, |cell| *cell)?;
        let sources: Vec<_> = faces.iter().map(|face| (face.cell, face.side)).collect();
        assert_eq!(
            sources,
            [
                (0, 0),
                (0, 1),
                (0, 2),
                (1, 0),
                (1, 1),
                (2, 0),
                (2, 1),
                (2, 2)
            ]
        );
        // 第四个单元再次使用首个共享面，须回退并先报告该错误。
        assert_eq!(
            boundary_faces(
                &points,
                &[cells[0], cells[1], cells[2], [0, 1, 2, 6], [9; 4]]
            ),
            Err(MeshError::InvalidIncidence { face: [0, 1, 2] })
        );
        Ok(())
    }

    #[test]
    fn sources_skip_shared_sides_without_renumbering() -> Result<(), MeshError> {
        // 共享面分别位于局部面 3 和 0，第二个单元的外向面号从 1 开始。
        let tagged = [(CELLS[0], 20), ([4, 1, 2, 0], 10)];
        let faces = boundary_faces_by(&POINTS, &tagged, |item| item.0)?;
        let mut triangles = Vec::new();
        let mut labels = Vec::new();
        for face in faces {
            let (cell, label) = tagged[face.cell];
            assert_eq!(face.nodes, oriented_faces(cell)[face.side]);
            labels.push((label, face.side));
            triangles.push(face.nodes);
        }
        assert_eq!(
            labels,
            [(20, 0), (20, 1), (20, 2), (10, 1), (10, 2), (10, 3)]
        );
        triangles.sort_unstable_by_key(|face| key(*face));
        assert_eq!(triangles, boundary_faces(&POINTS, &tagged.map(|t| t.0))?);
        Ok(())
    }

    #[test]
    fn sources_report_original_cell_on_failure() {
        let tagged = [(CELLS[0], 20), ([0, 1, 2, 4], 10)];
        assert_eq!(
            boundary_faces_by(&POINTS, &tagged, |item| item.0),
            Err(MeshError::InvalidTet { cell: 1 })
        );
    }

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
