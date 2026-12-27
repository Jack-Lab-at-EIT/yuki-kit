use super::*;
use crate::boundary::boundary_faces;

// 右手坐标系，单位 mm。两个正向四面体在 z=0 共享面，单元中心为 (3,3,3)、(3,3,-6)。
const POINTS: [Point; 5] = [
    [0., 0., 0.],
    [12., 0., 0.],
    [0., 12., 0.],
    [0., 0., 12.],
    [0., 0., -24.],
];
const CELLS: [Tet; 2] = [[0, 1, 2, 3], [0, 2, 1, 4]];

fn assert_distance(actual: Option<f64>, expected: f64) {
    // 整数中心可精确表示，容许三次开方和两次加法产生的舍入误差。
    let tolerance = 16. * f64::EPSILON * expected;
    assert!(
        actual.is_some_and(|value| (value - expected).abs() <= tolerance),
        "expected {expected} mm, got {actual:?}"
    );
}

#[test]
fn queue_orders_positive_distances_then_cell_ids() {
    // 正无穷候选必须让位于所有有限路径，等距时先访问编号较小的单元。
    let lengths = [
        f64::INFINITY,
        f64::MAX,
        1.,
        f64::from_bits(1),
        1.,
        f64::MIN_POSITIVE,
    ];
    let mut queue: BinaryHeap<_> = lengths
        .into_iter()
        .enumerate()
        .map(|(cell, length)| Step { cell, length })
        .collect();
    for cell in [3, 5, 2, 4, 1, 0] {
        assert_eq!(queue.pop().map(|step| step.cell), Some(cell));
    }
}

#[test]
fn borrowed_records_keep_boundary_order_and_route_through_face_centers() -> Result<(), MeshError> {
    let cells = [(7, CELLS[1]), (2, CELLS[0])];
    // 打乱面键、绕序和标签。源索引只对应输入行号。
    let boundary = [
        (9, [1, 3, 2]),
        (3, [1, 2, 4]),
        (8, [0, 1, 3]),
        (1, [0, 2, 3]),
        (5, [0, 1, 4]),
        (4, [0, 2, 4]),
    ];
    assert!(is_face_connected_by(&POINTS, &cells, |cell| cell.1)?);
    let mut paths = TetPaths::new_by(&POINTS, &cells, &boundary, |cell| cell.1, |face| face.1)?;

    // 共享面中心为 (4,4,0)，不在两个单元中心的连线上。
    let crossing = 11_f64.sqrt() + 38_f64.sqrt();
    let upper = 3_f64.sqrt();
    let lower = 6_f64.sqrt();
    assert_distance(paths.max_distance(&[0], || false)?, upper + crossing);
    assert_distance(paths.max_distance(&[1], || false)?, lower + crossing);
    assert_distance(paths.max_distance(&[0, 1], || false)?, lower);
    // 同一单元的多个源按最近距离初始化，重复源和顺序不影响结果。
    for sources in [[2, 0, 0], [0, 0, 2]] {
        assert_distance(paths.max_distance(&sources, || false)?, upper + crossing);
    }
    assert_eq!(paths.max_distance(&[], || false)?, None);
    Ok(())
}

#[test]
fn shared_edge_does_not_connect_regions_and_each_region_needs_a_source() -> Result<(), MeshError> {
    let mut points = POINTS.to_vec();
    points.push([0., -12., 0.]);
    let cells = [CELLS[0], [0, 1, 5, 4]];
    assert!(!is_face_connected_by(&points, &cells, |cell| *cell)?);
    assert_eq!(face_components_by(&points, &cells, |cell| *cell)?, [0, 1]);
    let mut faces = boundary_faces(&points, &cells)?;
    faces.sort_unstable_by_key(|face| face.contains(&4) || face.contains(&5));
    let mut paths = TetPaths::new_by(&points, &cells, &faces, |cell| *cell, |face| *face)?;
    assert_eq!(paths.max_distance(&[0], || false)?, None);
    assert!(paths.max_distance(&[0, 4], || false)?.is_some());
    assert!(!paths.is_face_connected(|| false)?);
    assert_eq!(paths.max_distance(&[4], || false)?, None);
    Ok(())
}

#[test]
fn cancellation_and_invalid_sources_leave_the_next_query_clean() -> Result<(), MeshError> {
    let faces = boundary_faces(&POINTS, &CELLS)?;
    let mut paths = TetPaths::new_by(&POINTS, &CELLS, &faces, |cell| *cell, |face| *face)?;
    let last = faces.len() - 1;
    let before = paths.max_distance(&[last], || false)?;
    assert!(before.is_some());
    // 小图只需各一批，分别在重置距离、初始化入口和第一次弹出时取消。
    for stop in 1..=3 {
        let mut checks = 0;
        assert_eq!(
            paths.max_distance(&[0], || {
                checks += 1;
                checks == stop
            }),
            Err(MeshError::Cancelled)
        );
        assert_eq!(paths.max_distance(&[last], || false)?, before);
    }
    let triangle = faces.len();
    assert_eq!(
        paths.max_distance(&[0, triangle], || false),
        Err(MeshError::InvalidBoundary { triangle })
    );
    assert_eq!(paths.max_distance(&[last], || false)?, before);
    Ok(())
}

#[test]
fn repeated_sources_can_be_cancelled_and_retried() -> Result<(), MeshError> {
    let faces = boundary_faces(&POINTS, &CELLS)?;
    let mut paths = TetPaths::new_by(&POINTS, &CELLS, &faces, |cell| *cell, |face| *face)?;
    let expected = paths.max_distance(&[0], || false)?;
    let mut sources = vec![0; INTERVAL + 1];
    // 第二批的非法入口不应先于取消被读取。
    sources[INTERVAL] = faces.len();
    let mut checks = 0;
    assert_eq!(
        paths.max_distance(&sources, || {
            checks += 1;
            checks == 3
        }),
        Err(MeshError::Cancelled)
    );
    sources[INTERVAL] = 0;
    assert_eq!(paths.max_distance(&sources, || false)?, expected);
    assert_eq!(paths.max_distance(&[], || true)?, None);
    assert_eq!(paths.max_distance(&[0], || false)?, expected);
    Ok(())
}

#[test]
fn cycle_can_close_without_reaching_another_component() -> Result<(), MeshError> {
    // 四个单元绕 z 轴连成环，第五个只与环共用原点。
    let points = [
        [0.; 3],
        [0., 0., 1.],
        [1., 0., 0.],
        [0., 1., 0.],
        [-1., 0., 0.],
        [0., -1., 0.],
        [1., 0., -1.],
        [0., -1., -1.],
        [0., 0., -1.],
    ];
    let cells = [
        [0, 1, 2, 3],
        [0, 1, 4, 5],
        [0, 1, 3, 4],
        [0, 1, 5, 2],
        [0, 6, 7, 8],
    ];
    for (count, connected) in [(1, true), (2, false), (3, true), (4, true), (5, false)] {
        assert_eq!(
            is_face_connected_by(&points, &cells[..count], |t| *t)?,
            connected
        );
    }
    // 两个尚未相连的扇区在最后合并，夹在中间的独立单元只共用原点。
    let tagged = [(9, cells[0]), (2, cells[4]), (9, cells[1]), (2, cells[2])];
    assert_eq!(
        face_components_by(&points, &tagged[..3], |cell| cell.1)?,
        [0, 1, 2]
    );
    assert_eq!(
        face_components_by(&points, &tagged, |cell| cell.1)?,
        [0, 1, 0, 0]
    );
    assert_eq!(
        face_components_by(&points, &cells[..4], |cell| *cell)?,
        [0; 4]
    );
    Ok(())
}

#[test]
fn oversized_records_do_not_panic_or_hide_boundary_errors() {
    // 零大小记录可以表示任意切片长度，无需分配对应数量的输入数据。
    let records = vec![(); usize::MAX];
    let cell = |_: &()| CELLS[0];
    let face = |_: &()| [1, 2, 3];
    assert_eq!(
        face_components_by(&POINTS, &records, cell),
        Err(MeshError::NumericRange)
    );
    assert_eq!(
        is_face_connected_by(&POINTS, &records, cell),
        Err(MeshError::NumericRange)
    );
    assert_eq!(
        TetPaths::new_by(&POINTS, &records, &[], cell, face).err(),
        Some(MeshError::NumericRange)
    );
    assert_eq!(
        TetPaths::new_by(&POINTS, &CELLS[..1], &records, |t| *t, face).err(),
        Some(MeshError::InvalidBoundary { triangle: 1 })
    );
}

#[test]
fn rejects_invalid_mesh_before_traversal() {
    let empty: &[Tet] = &[];
    assert_eq!(
        face_components_by(&POINTS, empty, |cell| *cell),
        Err(MeshError::EmptyMesh)
    );
    assert_eq!(
        is_face_connected_by(&POINTS, empty, |cell| *cell),
        Err(MeshError::EmptyMesh)
    );
    let mut points = POINTS;
    points[4][2] = f64::NAN;
    assert_eq!(
        is_face_connected_by(&points, &CELLS, |cell| *cell),
        Err(MeshError::NonFinitePoint { node: 4 })
    );
    for (bad, error) in [
        ([0, 1, 2, 5], MeshError::MissingNode { cell: 1, node: 5 }),
        ([0, 2, 2, 4], MeshError::InvalidTet { cell: 1 }),
        ([0, 1, 2, 4], MeshError::InvalidTet { cell: 1 }),
    ] {
        let cells = [CELLS[0], bad];
        assert_eq!(
            face_components_by(&POINTS, &cells, |cell| *cell),
            Err(error)
        );
        assert_eq!(
            is_face_connected_by(&POINTS, &cells, |cell| *cell),
            Err(error)
        );
        assert_eq!(
            TetPaths::new_by(
                &POINTS,
                &cells,
                &[] as &[crate::Face],
                |cell| *cell,
                |face| *face
            )
            .err(),
            Some(error)
        );
    }
    assert!(matches!(
        is_face_connected_by(&POINTS, &[CELLS[0]; 2], |cell| *cell),
        Err(MeshError::InvalidIncidence { .. })
    ));
    assert!(matches!(
        face_components_by(&POINTS, &[CELLS[0]; 2], |cell| *cell),
        Err(MeshError::InvalidIncidence { .. })
    ));
}

#[test]
fn rejects_missing_repeated_internal_and_unknown_boundary_faces() -> Result<(), MeshError> {
    let mut faces = boundary_faces(&POINTS, &CELLS)?;
    let error = |faces: &[crate::Face]| {
        TetPaths::new_by(&POINTS, &CELLS, faces, |cell| *cell, |face| *face).err()
    };
    assert_eq!(error(&faces[1..]), Some(MeshError::IncompleteBoundary));
    let [a, b, c] = faces[0];
    for invalid in [[a, c, b], [0, 1, 2], [0, 1, 99]] {
        faces[2] = invalid;
        assert_eq!(
            error(&faces),
            Some(MeshError::InvalidBoundary { triangle: 2 })
        );
    }
    Ok(())
}

#[test]
fn offset_sum_keeps_the_first_roundoff_and_the_remaining_terms() {
    let large = 2_f64.powi(60);
    // 将首次舍入放在各次加法上。随后消去大项时，先前的低位必须保留。
    for i in 0..5 {
        let mut terms = [0.; 5];
        terms[i] = 1.;
        if i < 4 {
            terms[i + 1] = -large;
            assert_eq!(offset_sum(large, terms), 1.);
        } else {
            assert_eq!(offset_sum(large, terms), large);
        }
    }
    // 两个不同尺度的残差在高位相消后仍会参与求和。
    assert_eq!(
        offset_sum(large, [1., f64::EPSILON, -large, -1., 0.]),
        f64::EPSILON
    );
}

#[test]
fn translation_does_not_erase_the_center_distance() -> Result<(), MeshError> {
    let offset = 2_f64.powi(52);
    let points =
        [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|p| p.map(|x| x + offset));
    let cells = [[0, 1, 2, 3]];
    let faces = boundary_faces(&points, &cells)?;
    let mut paths = TetPaths::new_by(&points, &cells, &faces, |c| *c, |f| *f)?;
    assert_distance(paths.max_distance(&[0], || false)?, 11_f64.sqrt() / 12.);
    Ok(())
}

#[test]
fn overflowing_return_edge_does_not_invalidate_a_finite_route() -> Result<(), MeshError> {
    let points = [
        [0.; 3],
        [1e307, 0., 0.],
        [0., 1e307, 0.],
        [1.6e308; 3],
        [-1.6e308; 3],
    ];
    let faces = boundary_faces(&points, &CELLS)?;
    let mut paths = TetPaths::new_by(&points, &CELLS, &faces, |c| *c, |f| *f)?;
    let source = faces
        .iter()
        .position(|f| !f.contains(&0) && f.contains(&3))
        .ok_or(MeshError::IncompleteBoundary)?;
    let result = paths.max_distance(&[source], || false)?;
    assert!(result.is_some_and(|d| (1.6e308..1.65e308).contains(&d)));
    Ok(())
}

#[test]
fn winding_preserves_small_residuals_across_extreme_coordinates() -> Result<(), MeshError> {
    for x in [1e16, 1e308] {
        let points = [[0.; 3], [x, 0., 0.], [-x, 1., 0.], [1., 0., 1.]];
        let cells = [[0, 1, 2, 3]];
        let mut faces = crate::boundary::oriented_faces(cells[0]);
        for _ in 0..2 {
            let mut paths = TetPaths::new_by(&points, &cells, &faces, |c| *c, |f| *f)?;
            assert_distance(paths.max_distance(&[0], || false)?, 3_f64.sqrt() / 12.);
            faces[0].swap(1, 2);
        }
    }
    Ok(())
}

#[test]
fn shared_vertex_does_not_connect_components() -> Result<(), MeshError> {
    let mut points = POINTS.to_vec();
    points.extend([[-12., 0., 0.], [0., -12., 0.]]);
    let cells = [CELLS[0], [0, 6, 5, 4]];
    let faces = boundary_faces(&points, &cells)?;
    let mut paths =
        TetPaths::new_by_cancellable(&points, &cells, &faces, |c| *c, |f| *f, || false)?;
    assert!(!paths.is_face_connected(|| false)?);
    Ok(())
}

#[test]
fn cancellation_during_pairing_and_boundary_visit_discards_graph() -> Result<(), MeshError> {
    use std::cell::Cell;
    let faces = boundary_faces(&POINTS, &CELLS)?;
    for during_pairing in [true, false] {
        let stop = Cell::new(false);
        let result = TetPaths::new_by_cancellable(
            &POINTS,
            &CELLS,
            &faces,
            |c| {
                if during_pairing {
                    stop.set(true);
                }
                *c
            },
            |f| {
                stop.set(true);
                *f
            },
            || stop.get(),
        );
        assert!(matches!(result, Err(MeshError::Cancelled)));
    }
    let mut graph =
        TetPaths::new_by_cancellable(&POINTS, &CELLS, &faces, |c| *c, |f| *f, || false)?;
    let expected = graph.max_distance(&[0, 1], || false)?;
    let mut polls = 0;
    assert_eq!(
        graph.is_face_connected(|| {
            polls += 1;
            polls > 1
        }),
        Err(MeshError::Cancelled)
    );
    assert!(graph.is_face_connected(|| false)?);
    assert_eq!(graph.max_distance(&[1, 0], || false)?, expected);
    Ok(())
}

#[test]
fn cancellation_stops_pairing_before_next_batch() -> Result<(), MeshError> {
    use std::cell::Cell;
    // 分离的单元不会触发共享面所需的额外节点访问。
    let mut points = Vec::new();
    let mut cells = Vec::new();
    for _ in 0..=INTERVAL {
        let n = u32::try_from(points.len()).map_err(|_| MeshError::NumericRange)?;
        points.extend_from_slice(&POINTS[..4]);
        cells.push([n, n + 1, n + 2, n + 3]);
    }
    let visits = Cell::new(0);
    let graph = TetPaths::new_by_cancellable(
        &points,
        &cells,
        &[] as &[Face],
        |c| {
            visits.set(visits.get() + 1);
            *c
        },
        |f| *f,
        || visits.get() > 0,
    );
    assert!(matches!(graph, Err(MeshError::Cancelled)));
    assert_eq!(visits.get(), INTERVAL);
    Ok(())
}
