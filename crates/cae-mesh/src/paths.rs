//! 四面体共享面图和从外边界出发的最短路径。长度与输入坐标同单位。
use crate::{
    Face, MeshError, Point, Tet,
    boundary::{INTERVAL, Slot, check_cancelled, checkpoint, pair_faces},
    norm,
};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

mod components;
pub(crate) use components::component_forest;
pub use components::{face_components_by, is_face_connected_by};

#[derive(Clone, Copy)]
struct Step {
    cell: usize,
    length: f64,
}

impl Ord for Step {
    fn cmp(&self, other: &Self) -> Ordering {
        // 距离由正长度累加，溢出时为正无穷。符号位恒为零，位序就是距离序。
        other
            .length
            .to_bits()
            .cmp(&self.length.to_bits())
            .then_with(|| other.cell.cmp(&self.cell))
    }
}

impl PartialOrd for Step {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Step {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Step {}

const NO_NEIGHBOR: Step = Step {
    cell: usize::MAX,
    length: 0.0,
};

/// 可复用的多源路径图。边经共享面中心连接两侧的单元中心。
pub struct TetPaths {
    // 局部面号直接索引，外边界保留空槽，遍历顺序与四面体面序一致。
    neighbors: Vec<[Step; 4]>,
    entrances: Vec<Step>,
    distances: Vec<f64>,
    queue: BinaryHeap<Step>,
}

impl TetPaths {
    /// 按给定外边界顺序建立入口，节点访问器须稳定。
    ///
    /// # Errors
    /// 拒绝非法单元、面入射和不完整或重复的边界，以及不可表示的距离或图容量。
    pub fn new_by<T, F>(
        points: &[Point],
        cells: &[T],
        boundary: &[F],
        nodes: impl Fn(&T) -> Tet,
        face_nodes: impl Fn(&F) -> Face,
    ) -> Result<Self, MeshError> {
        Self::new_by_cancellable(points, cells, boundary, nodes, face_nodes, || false)
    }

    /// 与 [Self::new_by] 使用相同的边界顺序，分批检查取消。单次分配和访问器不可抢占。
    ///
    /// # Errors
    /// 除 [Self::new_by] 的错误，取消时返回 [MeshError::Cancelled]，不交付部分图。
    pub fn new_by_cancellable<T, F>(
        points: &[Point],
        cells: &[T],
        boundary: &[F],
        nodes: impl Fn(&T) -> Tet,
        face_nodes: impl Fn(&F) -> Face,
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<Self, MeshError> {
        check_cancelled(&mut cancelled)?;
        let mut neighbors = Vec::new();
        neighbors
            .try_reserve_exact(cells.len())
            .map_err(|_| MeshError::NumericRange)?;
        for chunk in cells.chunks(INTERVAL) {
            check_cancelled(&mut cancelled)?;
            neighbors.resize(neighbors.len() + chunk.len(), [NO_NEIGHBOR; 4]);
        }
        let segment = |slot: Slot, face: Face| {
            let cell = slot.cell();
            let node = nodes(&cells[cell])[slot.side()];
            let opposite = *points
                .get(node as usize)
                .ok_or(MeshError::MissingNode { cell, node })?;
            center_distance(face.map(|i| points[i as usize]), opposite)
        };
        let faces = pair_faces(
            points,
            cells,
            &nodes,
            boundary.len(),
            &mut cancelled,
            crate::validate_cell,
            |face, a, b| {
                let length = finite(segment(a, face)? + segment(b, face)?)?;
                neighbors[a.cell()][a.side()] = Step {
                    cell: b.cell(),
                    length,
                };
                neighbors[b.cell()][b.side()] = Step {
                    cell: a.cell(),
                    length,
                };
                Ok(())
            },
        )?;
        check_cancelled(&mut cancelled)?;
        let mut entrances = Vec::with_capacity(boundary.len().min(faces.count()));
        faces.visit(boundary, face_nodes, &mut cancelled, |slot, face| {
            let cell = slot.cell();
            let length = segment(slot, face)?;
            entrances.push(Step { cell, length });
            Ok(())
        })?;
        check_cancelled(&mut cancelled)?;
        let mut distances = Vec::with_capacity(cells.len());
        for chunk in neighbors.chunks(INTERVAL) {
            check_cancelled(&mut cancelled)?;
            distances.resize(distances.len() + chunk.len(), f64::INFINITY);
        }
        check_cancelled(&mut cancelled)?;
        Ok(Self {
            neighbors,
            entrances,
            distances,
            queue: BinaryHeap::new(),
        })
    }

    /// 从首个单元沿已配对的共享面做无权遍历。多入口覆盖所有单元并不保证连通。
    /// 复用距离数组标记访问状态，取消后可以重新判定或查询路径。
    ///
    /// # Errors
    /// 调用者取消时返回 [MeshError::Cancelled]。
    pub fn is_face_connected(
        &mut self,
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<bool, MeshError> {
        for chunk in self.distances.chunks_mut(INTERVAL) {
            check_cancelled(&mut cancelled)?;
            chunk.fill(f64::INFINITY);
        }
        let mut pending = std::collections::VecDeque::from([0]);
        self.distances[0] = 0.;
        let mut reached = 0;
        while let Some(cell) = pending.pop_front() {
            checkpoint(reached, &mut cancelled)?;
            reached += 1;
            for step in &self.neighbors[cell] {
                if step.cell == NO_NEIGHBOR.cell {
                    continue;
                }
                if self.distances[step.cell].is_infinite() {
                    self.distances[step.cell] = 0.;
                    pending.push_back(step.cell);
                }
            }
        }
        Ok(reached == self.neighbors.len())
    }

    /// 返回各单元到最近入口的图距离最大值。入口用零基边界面号指定。
    /// 空入口或存在不可达单元时返回 None。重置、入口遍历和搜索期间分批检查取消；
    /// 空入口直接返回，取消后可以再次查询。
    ///
    /// # Errors
    /// 入口越界、距离溢出或调用者取消时返回错误。
    pub fn max_distance(
        &mut self,
        sources: &[usize],
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<Option<f64>, MeshError> {
        if sources.is_empty() {
            return Ok(None);
        }
        for chunk in self.distances.chunks_mut(INTERVAL) {
            check_cancelled(&mut cancelled)?;
            chunk.fill(f64::INFINITY);
        }
        self.queue.clear();
        for (index, &face) in sources.iter().enumerate() {
            checkpoint(index, &mut cancelled)?;
            enqueue(
                &mut self.distances,
                &mut self.queue,
                *self
                    .entrances
                    .get(face)
                    .ok_or(MeshError::InvalidBoundary { triangle: face })?,
            );
        }
        let mut reached = 0usize;
        let mut longest = 0.0;
        let mut popped = 0usize;
        while let Some(Step { cell, length }) = self.queue.pop() {
            // 过期候选可能连续出堆，按总弹出数和有效访问数检查，重合时只轮询一次。
            let stale = length > self.distances[cell];
            if popped.is_multiple_of(INTERVAL) || (!stale && reached.is_multiple_of(INTERVAL)) {
                check_cancelled(&mut cancelled)?;
            }
            popped += 1;
            if stale {
                continue;
            }
            finite(length)?;
            reached += 1;
            longest = length;
            for step in &self.neighbors[cell] {
                if step.cell == NO_NEIGHBOR.cell {
                    continue;
                }
                if self.distances[step.cell] <= length {
                    continue;
                }
                enqueue(
                    &mut self.distances,
                    &mut self.queue,
                    Step {
                        cell: step.cell,
                        length: length + step.length,
                    },
                );
            }
        }
        Ok((reached == self.distances.len()).then_some(longest))
    }
}

fn finite(value: f64) -> Result<f64, MeshError> {
    value
        .is_finite()
        .then_some(value)
        .ok_or(MeshError::NumericRange)
}

// 面中心到单元中心的位移等于三条对顶点差向量之和的 1/12。
// 对六项坐标做浮点展开，保留平移或异号相消时的低位。极值按二的幂缩放。
fn center_distance(face: [Point; 3], opposite: Point) -> Result<f64, MeshError> {
    let delta = std::array::from_fn(|i| {
        let scale = if opposite[i].abs() > f64::MAX / 8.
            || face.iter().any(|p| p[i].abs() > f64::MAX / 8.)
        {
            0.125
        } else {
            1.
        };
        let [a, b, c] = face.map(|point| point[i] * scale);
        let offset = -opposite[i] * scale;
        offset_sum(a, [offset, b, offset, c, offset]) / (12. * scale)
    });
    let distance = finite(norm(delta))?;
    if distance == 0. {
        return Err(MeshError::NumericRange);
    }
    Ok(distance)
}

// 只有出现非零舍入残差时才需要多项展开。首个残差之前，展开始终只有一项。
fn offset_sum(mut sum: f64, terms: [f64; 5]) -> f64 {
    for (i, &term) in terms.iter().enumerate() {
        let (next, low) = crate::two_sum(term, sum);
        if low != 0. {
            let mut parts = [low, next, 0., 0., 0., 0.];
            let mut len = 2;
            for &rest in &terms[i + 1..] {
                len = crate::add_component(&mut parts, len, rest);
            }
            return parts[..len].iter().sum();
        }
        sum = next;
    }
    sum
}

fn enqueue(distances: &mut [f64], queue: &mut BinaryHeap<Step>, step: Step) {
    // 溢出的候选排在所有有限路径之后，出队时仍没有更短路径才报错。
    if step.length < distances[step.cell]
        || (step.length.is_infinite() && distances[step.cell].is_infinite())
    {
        distances[step.cell] = step.length;
        queue.push(step);
    }
}

#[cfg(test)]
mod tests;
