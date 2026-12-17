//! 规则立方格沿体对角线剖分，分别测量外边界、建图、连通与单源查询。
use cae_mesh::{Point, Tet, boundary::boundary_faces, paths::TetPaths};
use std::time::{Duration, Instant};

fn grid(n: u32) -> (Vec<Point>, Vec<Tet>) {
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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let n = match args.next().as_deref() {
        Some("25") => 25,
        Some("55") => 55,
        _ => return Err("usage: paths_benchmark <25|55> <1|5>".into()),
    };
    let runs = match args.next().as_deref() {
        Some("1") => 1,
        Some("5") => 5,
        _ => return Err("expected 1 or 5 runs".into()),
    };
    let (points, cells) = grid(n);
    let mut samples: [Vec<Duration>; 4] = std::array::from_fn(|_| Vec::new());
    let mut reference = None;
    for _ in 0..runs {
        let start = Instant::now();
        let faces = boundary_faces(&points, &cells)?;
        samples[0].push(start.elapsed());
        assert_eq!(faces.len(), 12 * (n * n) as usize);
        let start = Instant::now();
        let mut graph = TetPaths::new_by(&points, &cells, &faces, |c| *c, |f| *f)?;
        samples[1].push(start.elapsed());
        let start = Instant::now();
        assert!(graph.is_face_connected(|| false)?);
        samples[2].push(start.elapsed());
        let start = Instant::now();
        let distance = graph.max_distance(&[0], || false)?.ok_or("unreachable")?;
        samples[3].push(start.elapsed());
        assert_eq!(*reference.get_or_insert(distance), distance);
    }
    let medians = samples.map(|mut values| {
        values.sort_unstable();
        values[runs / 2]
    });
    println!(
        "cells={} boundary/build/connected/distance={medians:?} result={reference:?}",
        cells.len()
    );
    Ok(())
}
