//! 从带标签的体单元提取表面，再按三角形的局部边号遍历邻面。

use cae_mesh::{MeshError, Point, boundary::boundary_faces_by, surface::closed_neighbours};

const POINTS: [Point; 6] = [
    [0., 0., 0.],
    [1., 0., 0.],
    [0., 1., 0.],
    [0., 0., 1.],
    [0., -1., 0.],
    [0., 0., -1.],
];

#[test]
fn crossing_the_equator_changes_the_source_cell() -> Result<(), MeshError> {
    let cells = [([0, 1, 2, 3], "upper"), ([0, 2, 1, 5], "lower")];
    let outside = boundary_faces_by(&POINTS, &cells, |cell| cell.0)?;
    let triangles: Vec<_> = outside.iter().map(|face| face.nodes).collect();
    let neighbours = closed_neighbours(&triangles)?;
    assert_eq!(triangles.len(), 6);
    for (index, across) in neighbours.iter().enumerate() {
        let [a, b, c] = triangles[index];
        for ([start, end], &other) in [[a, b], [b, c], [c, a]].into_iter().zip(across) {
            let other = other as usize;
            let [x, y, z] = triangles[other];
            assert!([[x, y], [y, z], [z, x]].contains(&[end, start]));
            let crosses = cells[outside[index].cell].1 != cells[outside[other].cell].1;
            assert_eq!(crosses, start < 3 && end < 3);
        }
    }
    Ok(())
}

#[test]
fn touching_along_one_edge_passes_face_pairing_but_fails_surface_check() -> Result<(), MeshError> {
    let cells = [[0, 1, 2, 3], [0, 1, 4, 5]];
    let outside = boundary_faces_by(&POINTS, &cells, |cell| *cell)?;
    let triangles: Vec<_> = outside.iter().map(|face| face.nodes).collect();
    assert_eq!(triangles.len(), 8);
    assert_eq!(
        closed_neighbours(&triangles),
        Err(MeshError::NonManifoldEdge { edge: [0, 1] })
    );
    Ok(())
}

#[test]
fn paired_faces_across_groups_keep_boundary_order() -> Result<(), MeshError> {
    use cae_mesh::boundary::{orient_boundary, oriented_faces};
    // 首尾两个单元跨段共享底面，中间单元各自使用独立的节点。
    let mut points = POINTS.to_vec();
    let mut cells = vec![[0, 1, 2, 3]];
    let mut expected = oriented_faces(cells[0])[..3].to_vec();
    for index in 0..3072_u32 {
        let start = 6 + index * 4;
        points.extend_from_slice(&POINTS[..4]);
        let cell = [start, start + 1, start + 2, start + 3];
        cells.push(cell);
        expected.extend(oriented_faces(cell));
    }
    let last = [0, 2, 1, 5];
    cells.push(last);
    expected.extend_from_slice(&oriented_faces(last)[..3]);
    expected.reverse();
    assert_eq!(orient_boundary(&points, &cells, &expected)?, expected);
    let source = boundary_faces_by(&points, &cells, |cell| *cell)?;
    assert!(
        source
            .iter()
            .map(|face| face.nodes)
            .eq(expected.iter().rev().copied())
    );
    // 独立的新顶点保证只有底面发生第三次入射。
    points.push([0., 0., 2.]);
    cells.push([0, 1, 2, points.len() as u32 - 1]);
    assert_eq!(
        boundary_faces_by(&points, &cells, |cell| *cell),
        Err(MeshError::InvalidIncidence { face: [0, 1, 2] })
    );
    cells.pop();
    expected[0] = [u32::MAX; 3];
    assert_eq!(
        orient_boundary(&points, &cells, &expected),
        Err(MeshError::InvalidBoundary { triangle: 0 })
    );
    Ok(())
}

#[test]
fn crowded_vertex_keeps_pairs_and_first_error_after_fallback() -> Result<(), MeshError> {
    use cae_mesh::boundary::{boundary_faces, oriented_faces};

    // 先消去共享底面，再让独立单元只共用原点，耗尽短链查找预算。
    let mut points = POINTS.to_vec();
    let mut cells = vec![[0, 1, 2, 3], [0, 2, 1, 5]];
    for _ in 0..12 {
        let a = points.len() as u32;
        points.extend_from_slice(&POINTS[1..4]);
        cells.push([0, a, a + 1, a + 2]);
    }
    let source = boundary_faces_by(&points, &cells, |c| *c)?;
    let mut expected = Vec::new();
    for (cell, &tet) in cells.iter().enumerate() {
        for (side, nodes) in oriented_faces(tet).into_iter().enumerate() {
            if cell >= 2 || side != 3 {
                expected.push((cell, side, nodes));
            }
        }
    }
    assert!(
        source
            .iter()
            .map(|f| (f.cell, f.side, f.nodes))
            .eq(expected)
    );

    let invalid = cells.len();
    cells.push([0; 4]);
    assert_eq!(
        boundary_faces(&points, &cells),
        Err(MeshError::InvalidTet { cell: invalid })
    );
    points.push([0., 0., 2.]);
    cells.insert(invalid, [0, 1, 2, points.len() as u32 - 1]);
    assert_eq!(
        boundary_faces(&points, &cells),
        Err(MeshError::InvalidIncidence { face: [0, 1, 2] })
    );
    Ok(())
}

// 与分项基准共用单位立方格剖分，改变未引用的点数不应影响任何面。
#[path = "../examples/support/mod.rs"]
mod support;

#[test]
fn node_density_preserves_grid_sources_and_diagnostics() -> Result<(), MeshError> {
    use cae_mesh::boundary::{boundary_faces, oriented_faces};

    let (mut points, mut cells) = support::grid(8);
    let reference = boundary_faces_by(&points, &cells, |c| *c)?;
    assert_eq!(reference.len(), 12 * 8 * 8);
    let mut duplicate = oriented_faces(cells[0])[0];
    duplicate.sort_unstable();
    // 分别覆盖十六桶、八桶、四桶、双桶、单桶和稀疏节点散列表。
    for size in [
        points.len(),
        cells.len() / 2,
        cells.len(),
        2 * cells.len(),
        3 * cells.len(),
        4 * cells.len() + 5,
    ] {
        points.resize(size, [0.; 3]);
        assert_eq!(boundary_faces_by(&points, &cells, |c| *c)?, reference);
        cells.push(cells[0]);
        assert_eq!(
            boundary_faces(&points, &cells),
            Err(MeshError::InvalidIncidence { face: duplicate })
        );
        cells.pop();
    }
    Ok(())
}
