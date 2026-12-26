//! 面连通的并查集。只需分量时跳过路径图和距离计算。
use crate::{MeshError, Point, Tet, boundary::pair_faces, validate_cell};

/// 判断所有单元能否经共享三角面互达。仅共边或共点不算连通。
///
/// # Errors
/// 空网格、无效单元、不一致的共享面或单元数量超出容量时返回错误。节点访问器须稳定。
pub fn is_face_connected_by<T>(
    points: &[Point],
    cells: &[T],
    nodes: impl Fn(&T) -> Tet,
) -> Result<bool, MeshError> {
    Ok(component_forest(points, cells, nodes, validate_cell)?.count == 1)
}

/// 按输入单元顺序返回面连通分量编号。仅共边或共点的单元没有直接连接。
///
/// 分量按其首个单元在 `cells` 中出现的顺序从零连续编号，与并查集选根无关。
/// 只需要判断是否连通时，可用 [is_face_connected_by] 省去编号数组。
///
/// # Errors
/// 空网格、无效单元、不一致的共享面或单元数量超出容量时返回错误。节点访问器须稳定。
pub fn face_components_by<T>(
    points: &[Point],
    cells: &[T],
    nodes: impl Fn(&T) -> Tet,
) -> Result<Vec<usize>, MeshError> {
    let forest = component_forest(points, cells, nodes, validate_cell)?;
    let mut labels = Vec::new();
    labels
        .try_reserve_exact(cells.len())
        .map_err(|_| MeshError::NumericRange)?;
    labels.extend(forest.labels());
    Ok(labels)
}

pub(crate) struct Components {
    links: Vec<isize>,
    pub(crate) count: usize,
}

impl Components {
    pub(crate) fn labels(mut self) -> impl Iterator<Item = usize> {
        // 合并结束后根不再需要记录大小。-1 表示尚未编号，-2 起依次编码分量。
        if self.count > 1 {
            for link in &mut self.links {
                if *link < 0 {
                    *link = -1;
                }
            }
        }
        let mut next = 0;
        (0..self.links.len()).map(move |cell| {
            if self.count == 1 {
                return 0;
            }
            let root = component_root(&mut self.links, cell);
            if self.links[root] == -1 {
                self.links[root] = -2 - next;
                next += 1;
            }
            (-2 - self.links[root]) as usize
        })
    }
}

pub(crate) fn component_forest<T>(
    points: &[Point],
    cells: &[T],
    nodes: impl Fn(&T) -> Tet,
    validate: impl FnMut(&[Point], Tet, usize) -> Result<(), MeshError>,
) -> Result<Components, MeshError> {
    // 根存分量大小的负值，其他位置存父节点。分配成功保证单元号和大小均能用 isize 表示。
    let mut links = Vec::<isize>::new();
    links
        .try_reserve_exact(cells.len())
        .map_err(|_| MeshError::NumericRange)?;
    links.resize(cells.len(), -1);
    let mut components = cells.len();
    pair_faces(
        points,
        cells,
        nodes,
        0,
        || false,
        validate,
        |_, a, b| {
            let mut a = component_root(&mut links, a.cell());
            let mut b = component_root(&mut links, b.cell());
            if a != b {
                // 小分量挂到大分量，闭环上的重复连通不再扣减分量数。
                if links[a] > links[b] {
                    std::mem::swap(&mut a, &mut b);
                }
                links[a] += links[b];
                links[b] = a as isize;
                components -= 1;
            }
            Ok(())
        },
    )?;
    Ok(Components {
        links,
        count: components,
    })
}

// 查找时将节点直接连向祖父，后续共享面只需沿压缩后的路径查找。
fn component_root(links: &mut [isize], mut cell: usize) -> usize {
    while links[cell] >= 0 {
        let parent = links[cell] as usize;
        if links[parent] < 0 {
            return parent;
        }
        links[cell] = links[parent];
        cell = links[cell] as usize;
    }
    cell
}
