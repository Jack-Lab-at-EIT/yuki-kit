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
    expected[0] = [u32::MAX; 3];
    assert_eq!(
        orient_boundary(&points, &cells, &expected),
        Err(MeshError::InvalidBoundary { triangle: 0 })
    );
    Ok(())
}
