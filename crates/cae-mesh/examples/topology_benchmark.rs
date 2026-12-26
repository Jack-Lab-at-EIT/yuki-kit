//! 独立测量外边界、来源追溯、面连通与三角曲面邻接。每次只计一个操作。
mod support;
use cae_mesh::{
    Point, Tet,
    boundary::{boundary_faces, boundary_faces_by},
    paths::is_face_connected_by,
    surface::neighbours,
};
use std::time::Instant;

fn shuffled(points: &mut [Point], cells: &mut [Tet]) {
    // 固定种子重排节点，保持几何和单元顺序相同。
    let mut permutation: Vec<_> = (0..points.len()).collect();
    let mut seed = 42_u64;
    for i in (1..points.len()).rev() {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        permutation.swap(i, (seed >> 32) as usize % (i + 1));
    }
    let old = points.to_vec();
    for (i, &j) in permutation.iter().enumerate() {
        points[j] = old[i];
    }
    for cell in cells {
        *cell = cell.map(|n| permutation[n as usize] as u32);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let (mut points, mut cells) = if mode == "separate" {
        let mut points = Vec::with_capacity(1_000_000);
        let mut cells = Vec::with_capacity(250_000);
        for i in 0..250_000 {
            let a = 4 * i;
            points.extend([[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
            cells.push([a, a + 1, a + 2, a + 3]);
        }
        (points, cells)
    } else {
        support::grid(55)
    };
    if mode == "random" {
        shuffled(&mut points, &mut cells);
    }
    let surface = if mode == "surface" {
        let faces = boundary_faces(&points, &cells)?;
        // 每份节点编号占用独立区间，副本之间没有共边。
        (0..20)
            .flat_map(|i| faces.iter().map(move |face| face.map(|n| n + i * 200_000)))
            .collect()
    } else {
        Vec::new()
    };
    let start = Instant::now();
    let (result, expected) = match mode.as_str() {
        "connected" => (
            usize::from(is_face_connected_by(&points, &cells, |cell| *cell)?),
            1,
        ),
        "source" => (
            boundary_faces_by(&points, &cells, |cell| *cell)?.len(),
            36_300,
        ),
        "surface" => (neighbours(&surface)?.len(), 726_000),
        "separate" => (boundary_faces(&points, &cells)?.len(), 1_000_000),
        "random" | "boundary" => (boundary_faces(&points, &cells)?.len(), 36_300),
        _ => {
            return Err("expected boundary, source, connected, random, separate or surface".into());
        }
    };
    let micros = start.elapsed().as_micros();
    assert_eq!(result, expected);
    println!("{mode} result={result} micros={micros}");
    Ok(())
}
