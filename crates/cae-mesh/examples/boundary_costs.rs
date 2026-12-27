//! 单线程分项测量。输入准备、排序前复制和结果核对均在计时外。
mod support;

use cae_mesh::{
    Face, MeshError, Point, Tet,
    boundary::{boundary_faces, boundary_faces_by, orient_boundary, oriented_faces},
};
use std::{hint::black_box, time::Instant};

fn islands(paired: bool) -> (Vec<Point>, Vec<Tet>) {
    // 右手系，无量纲。各岛沿 x 轴平移，正向单元在 xy 平面两侧共享底面。
    let mut points = Vec::new();
    let mut cells = Vec::new();
    for i in 0..if paired { 24_000 } else { 48_000 } {
        let a = points.len() as u32;
        let x = f64::from(i) * 2.;
        points.extend([[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.], [x, 0., 1.]]);
        cells.push([a, a + 1, a + 2, a + 3]);
        if paired {
            points.push([x, 0., -1.]);
            cells.push([a, a + 2, a + 1, a + 4]);
        }
    }
    (points, cells)
}

// 与基线保持相同的三节点比较顺序，避免换用通用排序影响计时。
fn key([a, b, c]: Face) -> Face {
    let lo = a.min(b);
    let hi = a.max(b);
    [lo.min(c), lo.max(hi.min(c)), hi.max(c)]
}

fn measure<T>(name: &str, run: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let value = black_box(run());
    print!(" {name}={}", start.elapsed().as_nanos());
    value
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let shape = std::env::args()
        .nth(1)
        .ok_or("expected separate, paired or grid")?;
    let ((points, cells), expected) = match shape.as_str() {
        "separate" => (islands(false), 192_000),
        "paired" => (islands(true), 144_000),
        "grid" => (support::grid(20), 4_800),
        _ => return Err("expected separate, paired or grid".into()),
    };
    for sample in 0..22 {
        print!("{shape} sample={sample}");
        // 独立遍历全部入射面，校验和使每个键都参与计算。
        measure("keys", || {
            cells
                .iter()
                .flat_map(|&c| oriented_faces(c))
                .map(key)
                .fold([0_u64; 3], |sum, face| {
                    std::array::from_fn(|i| sum[i] + u64::from(face[i]))
                })
        });
        // 空边界使定向接口在完整配对后立即报告缺面，避免逐面匹配。
        assert_eq!(
            measure("pair", || orient_boundary(&points, &cells, &[])),
            Err(MeshError::IncompleteBoundary)
        );
        let source = measure("source", || boundary_faces_by(&points, &cells, |c| *c))?;
        assert_eq!(source.len(), expected);
        assert!(
            source
                .windows(2)
                .all(|w| (w[0].cell, w[0].side) < (w[1].cell, w[1].side))
        );
        let mut faces: Vec<_> = source
            .iter()
            .map(|f| {
                assert_eq!(f.nodes, oriented_faces(cells[f.cell])[f.side]);
                f.nodes
            })
            .collect();
        drop(source);
        measure("sort", || faces.sort_unstable_by_key(|&f| key(f)));
        let sorted = measure("total", || boundary_faces(&points, &cells))?;
        assert_eq!(faces, sorted);
        println!();
    }
    Ok(())
}
