//! 百万独立 Tet4 的串行基准。输入、计时与峰值内存口径见 ai-docs/benchmark/cae-mesh/README.md。

use std::hint::black_box;
use std::num::NonZeroUsize;
use std::time::Instant;

use cae_mesh::{Point, Tet, quality::tet_quality_by, section::section_tet_mesh_by};

const COUNT: u32 = 1_000_000;

struct Cell {
    nodes: Tet,
    region: u32,
}

fn fixture(dense: bool) -> (Vec<Point>, Vec<Cell>) {
    let mut points = Vec::with_capacity(4 * COUNT as usize);
    let mut cells = Vec::with_capacity(COUNT as usize);
    let rows = if dense { 10_000 } else { 100 };
    for i in 0..COUNT {
        let x = f64::from(i % 100) * 2.;
        let y = f64::from(i / 100 % rows) * 2.;
        let z = f64::from(i / 100 / rows) * 2.;
        points.extend([[x, y, z], [x + 1., y, z], [x, y + 1., z], [x, y, z + 1.]]);
        let start = i * 4;
        cells.push(Cell {
            nodes: [start, start + 1, start + 2, start + 3],
            region: i % 4,
        });
    }
    (points, cells)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [mode, runs] = args.as_slice() else {
        return Err("usage: mesh_benchmark <quality|sparse|dense> <1|7>".into());
    };
    if !matches!(mode.as_str(), "quality" | "sparse" | "dense")
        || !matches!(runs.as_str(), "1" | "7")
    {
        return Err("expected quality, sparse or dense and 1 or 7 runs".into());
    }
    let dense = mode == "dense";
    let (points, cells) = fixture(dense);
    let mut samples = Vec::new();
    for _ in 0..runs.parse::<usize>()? {
        let start = Instant::now();
        if mode == "quality" {
            let report = tet_quality_by(&points, &cells, NonZeroUsize::MIN, |cell| cell.nodes)?;
            black_box(&report);
            samples.push(start.elapsed());
            // 单位直角四面体的半径比为 (1 + √3) / 2。
            assert!((report.radius_ratio.min - (1. + 3_f64.sqrt()) / 2.).abs() < 1e-12);
        } else {
            let cut = section_tet_mesh_by(
                &points,
                &cells,
                [0., 0., 1.],
                0.495,
                || false,
                |cell| cell.nodes,
            )?;
            black_box(&cut);
            samples.push(start.elapsed());
            let expected = if dense { 1_000_000 } else { 10_000 };
            assert_eq!(cut.triangles.len(), expected);
            assert_eq!(cut.points.len(), 3 * expected);
            assert_eq!(cells[cut.triangles[0].source_tetrahedron].region, 0);
        }
    }
    samples.sort_unstable();
    println!("{mode} runs={runs} median={:?}", samples[samples.len() / 2]);
    Ok(())
}
