//! 拓扑与路径基准共用的规则四面体网格。
use cae_mesh::{Point, Tet};

/// 每轴 n 格，每格沿体对角线切成六个正向单元。
pub(super) fn grid(n: u32) -> (Vec<Point>, Vec<Tet>) {
    let row = n + 1;
    let layer = row * row;
    let mut points = Vec::with_capacity(row.pow(3) as usize);
    let mut cells = Vec::with_capacity(6 * n.pow(3) as usize);
    for z in 0..=n {
        for y in 0..=n {
            for x in 0..=n {
                points.push([x, y, z].map(f64::from));
                if x == n || y == n || z == n {
                    continue;
                }
                let a = x + y * row + z * layer;
                let b = a + 1 + row + layer;
                // 绕体对角线依次取立方体的其余六个顶点。
                let ring = [1, 1 + row, row, row + layer, layer, layer + 1, 1];
                for pair in ring.windows(2) {
                    cells.push([a, a + pair[0], a + pair[1], b]);
                }
            }
        }
    }
    (points, cells)
}
