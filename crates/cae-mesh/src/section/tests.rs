use super::*;

fn fixture(with_neighbor: bool) -> (Vec<Point>, Vec<Tet>) {
    let mut points = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    let mut cells = vec![[0, 1, 2, 3]];
    if with_neighbor {
        points.push([0.0, 0.0, -1.0]);
        cells.push([0, 2, 1, 4]);
    }
    (points, cells)
}

fn section_area(section: &TetSection) -> f64 {
    section
        .triangles
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.nodes.map(|node| section.points[node]);
            let area = dot(cross(sub(b, a), sub(c, a)), section.normal) / 2.0;
            assert!(area > 0.0);
            area
        })
        .sum()
}

#[test]
fn oblique_quadrilateral_has_scaled_normal_invariance_and_oriented_area() -> Result<(), MeshError> {
    let (points, cells) = fixture(false);
    let section = section_tet_mesh(&points, &cells, [1.0, 1.0, 0.0], 0.5, || false)?;
    assert_eq!(section.triangles.len(), 2);
    assert_eq!(section.points.len(), 4);
    assert!(
        section
            .points
            .iter()
            .all(|point| (point[0] + point[1] - 0.5).abs() < 1e-12)
    );
    assert!((section_area(&section) - 2.0_f64.sqrt() / 4.0).abs() < 1e-12);
    assert_eq!(
        section,
        section_tet_mesh(&points, &cells, [1e300, 1e300, 0.0], 0.5, || false)?
    );
    Ok(())
}

#[test]
fn neighboring_tetrahedra_share_cut_points_and_coincident_face_is_owned_once()
-> Result<(), MeshError> {
    let (points, cells) = fixture(true);
    let crossing = section_tet_mesh(&points, &cells, [1.0, 0.0, 0.0], 0.5, || false)?;
    assert_eq!(crossing.points.len(), 4);
    assert_eq!(crossing.triangles.len(), 2);
    let [first, second] = crossing.triangles.as_slice() else {
        panic!("expected one cut triangle from each neighboring tetrahedron");
    };
    assert_eq!(
        first
            .nodes
            .iter()
            .filter(|node| second.nodes.contains(node))
            .count(),
        2
    );
    assert_eq!(
        (first.source_tetrahedron, second.source_tetrahedron),
        (0, 1)
    );

    let coincident = section_tet_mesh(&points, &cells, [0.0, 0.0, 1.0], 0.5, || false)?;
    assert_eq!(coincident.triangles.len(), 1);
    assert_eq!(coincident.points.len(), 3);
    assert_eq!(coincident.triangles[0].source_tetrahedron, 0);
    assert!((section_area(&coincident) - 0.5).abs() < 1e-12);
    let reversed = section_tet_mesh(&points, &cells, [0.0, 0.0, -1.0], 0.5, || false)?;
    assert!((section_area(&reversed) - 0.5).abs() < 1e-12);
    Ok(())
}

#[test]
fn point_edge_tangency_and_extreme_fraction_do_not_emit_area() -> Result<(), MeshError> {
    let (points, cells) = fixture(false);
    for normal in [[0.0, 0.0, 1.0], [1.0, 1.0, 0.0]] {
        let tangent = section_tet_mesh(&points, &cells, normal, 1.0, || false)?;
        assert!(tangent.triangles.is_empty());
        assert!(tangent.points.is_empty());
    }
    Ok(())
}

#[test]
fn invalid_inputs_and_cancellation_return_specific_errors() -> Result<(), MeshError> {
    let (points, cells) = fixture(false);
    assert_eq!(
        section_tet_mesh(&points, &cells, [0.0; 3], 0.5, || false),
        Err(MeshError::InvalidNormal)
    );
    assert_eq!(
        section_tet_mesh(&points, &cells, [f64::INFINITY, 0.0, 1.0], 0.5, || false),
        Err(MeshError::InvalidNormal)
    );
    assert_eq!(
        section_tet_mesh(&points, &cells, [0.0, 0.0, 1.0], f64::NAN, || false),
        Err(MeshError::InvalidFraction)
    );
    assert_eq!(
        section_tet_mesh(&points, &cells, [0.0, 0.0, 1.0], 1.1, || false),
        Err(MeshError::InvalidFraction)
    );
    assert_eq!(
        section_tet_mesh(&points, &cells, [0.0, 0.0, 1.0], 0.5, || true),
        Err(MeshError::Cancelled)
    );
    assert_eq!(
        section_tet_mesh(&points, &[], [0.0, 0.0, 1.0], 0.5, || false),
        Err(MeshError::EmptyMesh)
    );
    assert_eq!(
        section_tet_mesh(&points, &[[0, 1, 2, 9]], [0.0, 0.0, 1.0], 0.5, || false),
        Err(MeshError::MissingNode { cell: 0, node: 9 })
    );
    let mut non_finite = points.clone();
    non_finite.push([f64::NAN, 0.0, 0.0]);
    assert_eq!(
        section_tet_mesh(&non_finite, &cells, [0.0, 0.0, 1.0], 0.5, || false),
        Err(MeshError::NonFinitePoint { node: 4 })
    );
    Ok(())
}

#[test]
fn non_positive_tetrahedron_is_rejected() -> Result<(), MeshError> {
    let (points, _) = fixture(false);
    assert_eq!(
        section_tet_mesh(&points, &[[0, 2, 1, 3]], [0.0, 0.0, 1.0], 0.5, || false),
        Err(MeshError::InvalidTet { cell: 0 })
    );
    Ok(())
}

#[test]
fn triangle_orientation_survives_extreme_coordinate_scales() -> Result<(), MeshError> {
    for scale in [1e-200, 1e200] {
        let points = [
            [0.0, 0.0, 0.0],
            [scale, 0.0, 0.0],
            [0.0, scale, 0.0],
            [0.0, 0.0, scale],
        ];
        let section = section_tet_mesh(&points, &[[0, 1, 2, 3]], [0.0, 0.0, 1.0], 0.5, || false)?;
        assert_eq!(section.triangles.len(), 1);
        let triangle = &section.triangles[0];
        let [a, b, c] = triangle.nodes.map(|node| section.points[node]);
        assert!(triangle_orientation(a, b, c, section.normal)? > 0.0);
    }
    Ok(())
}

#[test]
fn distant_nodes_do_not_snap_a_whole_cell_to_the_plane() -> Result<(), MeshError> {
    let (mut points, cells) = fixture(false);
    points.push([0., 0., 1e16]);
    let section = section_tet_mesh(&points, &cells, [0., 0., 1.], 0., || false)?;
    assert_eq!(section.triangles.len(), 1);
    assert_eq!(section.points.len(), 3);
    assert!(section.points.iter().all(|point| point[2] == 0.0));
    Ok(())
}

#[test]
fn projection_endpoints_keep_small_faces_near_a_distant_extreme() -> Result<(), MeshError> {
    let points = [
        [0., 0., 0.],
        [0., 0., 1.],
        [1., 0., 1.],
        [0., 1., 1.],
        [0., 0., -1e20],
    ];
    for (normal, fraction) in [([0., 0., 1.], 1.), ([0., 0., -1.], 0.)] {
        let section = section_tet_mesh(&points, &[[0, 1, 2, 3]], normal, fraction, || false)?;
        assert_eq!(section.triangles.len(), 1);
        assert!(section.points.iter().all(|p| p[2] == 1.));
        assert_eq!(section_area(&section), 0.5);
    }
    Ok(())
}

#[test]
fn thin_quad_is_split_along_a_diagonal() -> Result<(), MeshError> {
    let points = [[0., 0., -1.], [2., 0., -1.], [0., 2e-20, 1.], [0., 0., 1.]];
    let section = section_tet_mesh(&points, &[[0, 1, 2, 3]], [0., 0., 1.], 0.5, || false)?;
    assert_eq!(section.triangles.len(), 2);
    let shared: Vec<_> = section.triangles[0]
        .nodes
        .into_iter()
        .filter(|id| section.triangles[1].nodes.contains(id))
        .map(|id| section.points[id])
        .collect();
    assert_eq!(shared.len(), 2);
    // 矩形对角线必须同时跨越宽和高，面积和单独无法排除重叠。
    assert_eq!((shared[0][0] - shared[1][0]).abs(), 1.);
    assert_eq!((shared[0][1] - shared[1][1]).abs(), 1e-20);
    assert_eq!(section_area(&section), 1e-20);
    Ok(())
}

#[test]
fn tagged_cells_preserve_extreme_axis_orientation_and_face_order() -> Result<(), MeshError> {
    use crate::boundary::{boundary_faces, orient_boundary_by};
    let points = [[0.; 3], [1e150, 0., 0.], [0., 1e-50, 0.], [0., 0., 1e-50]];
    let cell = [0, 1, 2, 3];
    let tagged = [(cell, 42)];
    let faces = boundary_faces(&points, &[cell])?;
    let reversed: Vec<_> = faces.iter().map(|&[a, b, c]| (7, [a, c, b])).collect();
    assert_eq!(
        orient_boundary_by(&points, &tagged, &reversed, |t| t.0, |f| f.1)?,
        faces
    );
    let section = section_tet_mesh_by(&points, &tagged, [0., 0., 1.], 0.5, || false, |t| t.0)?;
    assert_eq!(section.triangles.len(), 1);
    assert_eq!(section.triangles[0].source_tetrahedron, 0);
    for invalid in [[0, 2, 1, 3], [0, 1, 2, 2]] {
        assert_eq!(
            boundary_faces(&points, &[invalid]),
            Err(MeshError::InvalidTet { cell: 0 })
        );
    }
    Ok(())
}

#[test]
fn changing_accessor_cannot_index_out_of_bounds() {
    let (points, cells) = fixture(false);
    let visited = std::cell::Cell::new(false);
    let result = section_tet_mesh_by(
        &points,
        &cells,
        [0., 0., 1.],
        0.5,
        || false,
        |cell| {
            if visited.replace(true) {
                [0, 1, 2, 4]
            } else {
                *cell
            }
        },
    );
    assert_eq!(result, Err(MeshError::MissingNode { cell: 0, node: 4 }));
}

#[test]
fn extreme_aspect_ratio_keeps_the_cut_across_positive_permutations() -> Result<(), MeshError> {
    let points = [[0.; 3], [1e200, 0., 0.], [0., 1e-200, 0.], [0., 0., 1e-200]];
    for cell in [[0, 1, 2, 3], [1, 0, 3, 2]] {
        let section = section_tet_mesh(&points, &[cell], [0., 0., 1.], 0.5, || false)?;
        assert_eq!(section.triangles.len(), 1);
        // 长短轴相乘为 1，截面两条直角边减半，面积为 1/8。
        assert!((section_area(&section) - 0.125).abs() <= f64::EPSILON);
    }
    assert_eq!(
        crate::boundary::boundary_faces(&points, &[[1, 2, 2, 3]]),
        Err(MeshError::InvalidTet { cell: 0 })
    );
    Ok(())
}

#[test]
fn shared_nodes_use_the_smaller_span_in_both_cell_orders() -> Result<(), MeshError> {
    // 在 z=0 的端点截取。共享底面略高于平面，只有长单元的容差会把底面吸附到平面。
    let points = [
        [0., 0., 1e-10],
        [1., 0., 1e-10],
        [0., 1., 1e-10],
        [0., 0., 1e6],
        [0., 0., 0.],
    ];
    let long = [0, 1, 2, 3];
    let short = [0, 2, 1, 4];
    for cells in [[long, short], [short, long]] {
        let cut = section_tet_mesh(&points, &cells, [0., 0., 1.], 0., || false)?;
        assert!(cut.triangles.is_empty() && cut.points.is_empty());
    }
    Ok(())
}

#[test]
fn short_cell_blocks_snap_across_bitmap_words() -> Result<(), MeshError> {
    // 只有共享点可能被吸附。遗漏短单元的一位标记就会把交点移到共享点。
    for shared in [63, 64, 127, 128] {
        let mut points = vec![[0.; 3]; shared];
        points[1] = [1., 0., 0.];
        points[2] = [0., 0., 1e6];
        points[3] = [0., 0., -1.];
        points[4] = [0., 0., -1e6];
        points.push([0., 1., 1e-10]);
        let long = [0, 1, shared as u32, 2];
        let short = [0, shared as u32, 1, 3];
        let fraction = 0.5;
        let cut = section_tet_mesh(&points, &[long, short], [0., 0., 1.], fraction, || false)?;
        assert!(cut.points.iter().any(|p| p[1] < 1. && p[1] > 0.99));
        assert!(!cut.points.contains(&points[shared]));
    }
    Ok(())
}

#[test]
fn snap_includes_the_exact_tolerance_but_excludes_distant_cells() -> Result<(), MeshError> {
    // z=0 处，第一个单元的跨度和全局上界同为 2。第二个单元完全在平面上方。
    let tolerance = 32. * f64::EPSILON;
    for height in [tolerance, tolerance.next_up()] {
        let points = [
            [0., 0., -1.],
            [1., 0., 0.],
            [0., 1., height],
            [0., 0., 1.],
            [2., 0., 0.25],
            [3., 0., 0.25],
            [2., 1., 0.25],
            [2., 0., 0.75],
        ];
        let cells = [[0, 1, 2, 3], [4, 5, 6, 7]];
        let cut = section_tet_mesh(&points, &cells, [0., 0., 1.], 0.5, || false)?;
        assert_eq!(cut.triangles.len(), 1);
        assert_eq!(cut.triangles[0].source_tetrahedron, 0);
        assert_eq!(cut.points.contains(&points[2]), height == tolerance);
    }
    Ok(())
}

#[test]
fn cancellation_during_node_projection_returns_no_partial_cut() {
    let (mut points, cells) = fixture(false);
    points.resize(2 * PROJECTION_INTERVAL + 1, points[0]);
    // 求投影范围和计算距离两次扫描的第二块。
    for cancel_at in [3, 6] {
        let polls = std::cell::Cell::new(0);
        let result = section_tet_mesh_by(
            &points,
            &cells,
            [0., 0., 1.],
            0.5,
            || {
                polls.set(polls.get() + 1);
                polls.get() == cancel_at
            },
            |_| panic!("节点投影取消后不应访问单元"),
        );
        assert_eq!(result, Err(MeshError::Cancelled));
    }
}

#[test]
fn tagged_oblique_cut_matches_plain_cells_across_bitmap_words() -> Result<(), MeshError> {
    let (mut points, cells) = fixture(false);
    let normal = [1., 1., 0.];
    let expected = section_tet_mesh(&points, &cells, normal, 0.5, || false)?;
    // 共享几何分别跨过位图首字、整字边界和最后一个不完整字。
    for start in [62, 64, 127] {
        points.resize(start, points[0]);
        points.extend_from_within(0..4);
        let tagged = [(42, cells[0].map(|node| node + start as u32))];
        let cut = section_tet_mesh_by(&points, &tagged, normal, 0.5, || false, |t| t.1)?;
        assert_eq!(cut, expected);
    }
    Ok(())
}

#[test]
fn distant_extrema_do_not_move_an_interior_cut() -> Result<(), MeshError> {
    let points = [
        [0., 0., -1.],
        [1., 0., -1.],
        [0., 1., -1.],
        [0., 0., 3.],
        [0., 0., -1e16],
        [0., 0., 1e16],
    ];
    for normal in [[0., 0., 1.], [0., 0., -1.], [1., 0., 1.]] {
        // 两个远处节点关于原点对称。移除它们后，用局部投影范围定位同一个平面。
        let cells = [[0, 1, 2, 3]];
        let fraction = if normal[2] < 0. { 0.75 } else { 0.25 };
        let local = section_tet_mesh(&points[..4], &cells, normal, fraction, || false)?;
        let global = section_tet_mesh(&points, &cells, normal, 0.5, || false)?;
        assert_eq!(global.triangles.len(), 1);
        assert!(global.points.iter().all(|&p| dot(p, normal).abs() < 1e-14));
        assert_eq!(global.points, local.points);
    }
    Ok(())
}

#[test]
fn sub_ulp_plane_offset_preserves_the_cut_area() -> Result<(), MeshError> {
    // z=1e16+1 不能表示，但它离两端均为 1，切出的直角边长应为 1/2。
    let points = [
        [0., 0., 1e16],
        [1., 0., 1e16],
        [0., 1., 1e16],
        [0., 0., 1e16 + 2.],
    ];
    let cut = section_tet_mesh(&points, &[[0, 1, 2, 3]], [0., 0., 1.], 0.5, || false)?;
    assert_eq!(section_area(&cut), 0.125);
    Ok(())
}

#[test]
fn interpolation_near_one_endpoint_is_independent_of_node_ids() -> Result<(), MeshError> {
    let mut points = [[0., 0., 50.], [0., 0., -1e16], [1., 0., 50.], [0., 1., 50.]];
    let fraction = 1. - 5e-15;
    let height = 50. - (1. - fraction) * (1e16 + 50.);
    for cell in [[1, 0, 2, 3], [0, 1, 2, 3]] {
        let cut = section_tet_mesh(&points, &[cell], [0., 0., 1.], fraction, || false)?;
        assert_eq!(cut.triangles.len(), 1);
        assert!(cut.points.iter().all(|p| (p[2] - height).abs() < 1e-13));
        points.swap(0, 1);
    }
    Ok(())
}

#[test]
fn oblique_plane_ignores_tangential_translation_of_extreme() -> Result<(), MeshError> {
    let mut points = [
        [0.; 3],
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 2.],
        [0., 0., 3.],
    ];
    let cut = |points: &[Point]| section_tet_mesh(points, &[[0, 1, 2, 3]], [1.; 3], 0.5, || false);
    let expected = cut(&points)?;
    points[4] = [1e17, -1e17, 3.];
    let actual = cut(&points)?;
    assert_eq!(actual.triangles, expected.triangles);
    assert_eq!(actual.points.len(), 3);
    for (a, b) in actual.points.iter().zip(expected.points) {
        assert!(norm(sub(*a, b)) < 1e-14, "{a:?} != {b:?}");
    }
    Ok(())
}

#[test]
fn opposite_large_coordinates_keep_the_midpoint_after_renumbering() -> Result<(), MeshError> {
    let mut points = [
        [1e16, 0., -1.],
        [1e16 + 4., 0., -1.],
        [1e16, 2., -1.],
        [-1e16 + 2., 0., 1.],
    ];
    for cell in [[0, 1, 2, 3], [3, 1, 2, 0]] {
        let cut = section_tet_mesh(&points, &[cell], [0., 0., 1.], 0.5, || false)?;
        assert_eq!(section_area(&cut), 1.);
        for point in [[1., 0., 0.], [3., 0., 0.], [1., 1., 0.]] {
            assert!(cut.points.contains(&point));
        }
        points.swap(0, 3);
    }
    Ok(())
}

#[test]
fn disjoint_nodes_and_late_duplicate_preserve_section_order() -> Result<(), MeshError> {
    let (tet, _) = fixture(false);
    let mut points = tet.clone();
    points.resize(64, [0.; 3]);
    points.extend(tet);
    let cells = [[0, 1, 2, 3], [64, 65, 66, 67]];
    for (normal, fraction, vertices, faces) in [([1., 1., 0.], 0.5, 8, 4), ([0., 0., 1.], 0., 6, 2)]
    {
        let cut = |cells: &[Tet]| section_tet_mesh(&points, cells, normal, fraction, || false);
        let section = cut(&cells)?;
        assert_eq!(section.points.len(), vertices);
        assert_eq!(section.triangles.len(), faces);
        assert_eq!(section.triangles[faces - 1].source_tetrahedron, 1);
        // 坐标重合的不同节点保留各自编号，末尾重复单元不能再次输出面片。
        assert_eq!(section, cut(&[cells[0], cells[1], cells[0]])?);
        assert_eq!(section, cut(&cells.repeat(9))?);
    }
    Ok(())
}

#[test]
fn shared_face_only_reached_by_snapping_is_emitted_once() -> Result<(), MeshError> {
    let (mut points, _) = fixture(false);
    for point in &mut points[..3] {
        point[2] = f64::EPSILON;
    }
    points.resize(8, [0.; 3]);
    let section = section_tet_mesh(&points, &[[0, 1, 2, 3]; 2], [0., 0., 1.], 0., || false)?;
    assert_eq!(section.points.len(), 3);
    assert_eq!(section.triangles.len(), 1);
    assert_eq!(section.triangles[0].source_tetrahedron, 0);
    Ok(())
}

#[test]
fn sparse_candidates_keep_sources_and_check_empty_blocks() -> Result<(), MeshError> {
    use std::cell::Cell;
    let (mut points, _) = fixture(false);
    points[3][2] = 0.25;
    let mut cells = vec![[0, 1, 2, 3]; 513];
    for index in [63, 64, 512] {
        let start = points.len() as u32;
        points.extend(fixture(false).0);
        cells[index] = [start, start + 1, start + 2, start + 3];
    }
    let reads = Cell::new(0);
    let nodes = |cell: &Tet| {
        reads.set(reads.get() + 1);
        *cell
    };
    let axis = [0., 0., 1.];
    let cut = section_tet_mesh_by(&points, &cells, axis, 0.5, || false, nodes)?;
    let sources: Vec<_> = cut.triangles.iter().map(|t| t.source_tetrahedron).collect();
    assert_eq!(sources, [63, 64, 512]);
    assert_eq!(reads.get(), cells.len() + 3);

    // 第二轮在 512 处取消。若跳过 256 处的空块检查，就会错误地访问最后一个单元。
    reads.set(0);
    let polls = Cell::new(0);
    let cancel = || {
        if reads.get() >= cells.len() {
            polls.set(polls.get() + 1);
        }
        polls.get() == 3
    };
    let result = section_tet_mesh_by(&points, &cells, axis, 0.5, cancel, nodes);
    assert_eq!(result, Err(MeshError::Cancelled));
    assert_eq!(reads.get(), cells.len() + 2);
    assert_eq!(polls.get(), 3);
    Ok(())
}

#[test]
fn oversized_tagged_slice_reports_first_cell_error_before_allocating_all_blocks() {
    let (points, _) = fixture(false);
    let records = vec![(); usize::MAX];
    let cut = section_tet_mesh_by(
        &points,
        &records,
        [0., 0., 1.],
        0.5,
        || false,
        |_| [0, 1, 4, 5],
    );
    assert_eq!(cut, Err(MeshError::MissingNode { cell: 0, node: 4 }));
}
