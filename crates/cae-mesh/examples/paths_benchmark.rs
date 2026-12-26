//! 规则立方格沿体对角线剖分，分别测量外边界、建图、连通与单源查询。
mod support;
use cae_mesh::{boundary::boundary_faces, paths::TetPaths};
use std::time::{Duration, Instant};
use support::grid;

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
