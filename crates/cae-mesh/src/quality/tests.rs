use super::*;

#[test]
fn distribution_matches_sorted_ranks_for_small_samples_and_ties() {
    for len in 1..=64 {
        let mut values: Vec<_> = (0..len)
            .map(|index| f64::from(index * 17 % 23 + 1))
            .collect();
        let mut sorted = values.clone();
        sorted.sort_unstable_by(f64::total_cmp);
        let last = sorted.len() - 1;
        assert_eq!(
            distribution(&mut values),
            QualityDistribution {
                min: sorted[0],
                p05: sorted[last * 5 / 100],
                p50: sorted[last / 2],
                p95: sorted[last * 95 / 100],
                max: sorted[last],
            },
            "sample size {len}",
        );
    }
}

#[test]
fn summary_handles_one_or_two_constant_columns() -> Result<(), MeshError> {
    let report = summarize(&mut [30.; 8], &mut [2.; 8], 1)?;
    assert_eq!(
        (
            report.worst_dihedral_element,
            report.worst_radius_ratio_element
        ),
        (0, 0)
    );
    assert_eq!(report.radius_ratio.p95, 2.);
    assert_eq!(report.min_dihedral_degrees.p05, 30.);
    let report = summarize(&mut [30.; 3], &mut [2., 2., 3.], 1)?;
    assert_eq!(report.radius_ratio.max, 3.);
    assert_eq!(report.worst_radius_ratio_element, 2);
    let report = summarize(&mut [30., 30., 15.], &mut [2.; 3], 1)?;
    assert_eq!(report.min_dihedral_degrees.min, 15.);
    assert_eq!(report.worst_dihedral_element, 2);
    Ok(())
}

#[test]
fn unit_scale_matches_normalized_edges_bitwise() -> Result<(), MeshError> {
    let points = [[0.; 3], [1., 0., 0.], [0.25, 1., 0.], [0.5, 0.125, 0.75]];
    let bits = |edges: [Point; 3]| edges.map(|p| p.map(f64::to_bits));
    let expected = bits([points[1], points[2], points[3]]);
    let reference = metrics(points)?;
    // 直接设置指数，避免 powi 的末位舍入改变测试输入。
    for exponent in [1023_u64 - 300, 1023, 1023 + 300] {
        let scale = f64::from_bits(exponent << 52);
        let vertices = points.map(|p| p.map(|x| x * scale));
        assert_eq!(bits(positive_edges(vertices, 0)?), expected);
        let scaled = metrics(vertices)?;
        // 归一化边必须逐位相同。独立调用 atan2 时允许末位舍入差异。
        assert!(
            (reference.min_dihedral_degrees - scaled.min_dihedral_degrees).abs()
                <= 16. * f64::EPSILON * reference.min_dihedral_degrees
        );
        assert_eq!(
            reference.radius_ratio.to_bits(),
            scaled.radius_ratio.to_bits()
        );
    }
    Ok(())
}

fn regular_points() -> [[f64; 3]; 4] {
    let root_three = 3.0_f64.sqrt();
    [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.5, root_three / 2.0, 0.0],
        [0.5, root_three / 6.0, (2.0_f64 / 3.0).sqrt()],
    ]
}

#[test]
fn regular_tetrahedron_quality_is_scale_and_rotation_invariant() -> Result<(), MeshError> {
    // 以正四面体解析值为基准，角度换算与平移相减给舍入误差留出余量。
    for scale in [1e-100, 1., 1e100] {
        let points = regular_points()
            .map(|[x, y, z]| [100. - 7. * y, 300. + 7. * x, -40. + 7. * z].map(|v| v * scale));
        let sample = metrics(points)?;
        assert!((sample.min_dihedral_degrees - (1.0_f64 / 3.).acos().to_degrees()).abs() < 1e-10);
        assert!((sample.radius_ratio - 1.).abs() < 1e-12);
    }
    Ok(())
}

#[test]
fn rejects_invalid_input_and_identifies_slivers() -> Result<(), MeshError> {
    let mut points = regular_points().to_vec();
    points.push([0.5, 0.3, 0.001]);
    let quality = tet_quality(&points, &[[0, 1, 2, 3], [0, 1, 2, 4]])?;
    assert_eq!(
        (
            quality.worst_dihedral_element,
            quality.worst_radius_ratio_element
        ),
        (1, 1)
    );
    assert!(quality.min_dihedral_degrees.min < 1. && quality.radius_ratio.max > 100.);
    for cell in [[0, 1, 2, 2], [0, 1, 3, 2]] {
        assert_eq!(
            tet_quality(&points, &[cell]),
            Err(MeshError::InvalidTet { cell: 0 })
        );
    }
    let mut invalid = regular_points();
    invalid[2][1] = f64::NAN;
    assert_eq!(metrics(invalid), Err(MeshError::NonFinitePoint { node: 2 }));
    assert_eq!(tet_quality(&points, &[]), Err(MeshError::EmptyMesh));
    Ok(())
}

#[test]
fn equal_extrema_keep_the_first_element_for_each_metric() -> Result<(), MeshError> {
    // 相同几何的 atan2 结果末位可能不同，直接用精确并列的指标验证编号。
    let report = summarize(&mut [30., 5., 20., 5.], &mut [1., 2., 4., 4.], 1)?;
    assert_eq!(report.worst_dihedral_element, 1);
    assert_eq!(report.worst_radius_ratio_element, 2);
    Ok(())
}

#[test]
fn parallel_summary_preserves_ranks_and_first_ties() -> Result<(), MeshError> {
    let mut angles = vec![30.; PARALLEL_SUMMARY_MIN];
    let mut ratios = vec![2.; PARALLEL_SUMMARY_MIN];
    angles[13] = 1.;
    ratios[17] = 5.;
    angles[PARALLEL_SUMMARY_MIN / 2..].fill(1.);
    ratios[PARALLEL_SUMMARY_MIN * 3 / 4..].fill(5.);
    let serial = summarize(&mut angles.clone(), &mut ratios.clone(), 1)?;
    let parallel = summarize(&mut angles, &mut ratios, 2)?;
    assert_eq!(parallel, serial);
    assert_eq!(parallel.worst_dihedral_element, 13);
    assert_eq!(parallel.worst_radius_ratio_element, 17);
    Ok(())
}

#[test]
fn parallel_report_preserves_extrema_and_the_first_error() -> Result<(), MeshError> {
    let mut points = regular_points().to_vec();
    points.push([0.5, 0.3, 0.001]);
    // 预算为四个线程，工作量恰好分成两个不等长的块。
    let mut cells = vec![[0, 1, 2, 3]; 2 * SAMPLES_PER_THREAD + 1];
    let worst = crate::workload_size(700, 23);
    cells[worst][3] = 4;
    let threads = NonZeroUsize::MIN.saturating_add(3);
    let serial = tet_quality(&points, &cells)?;
    let parallel = tet_quality_with_threads(&points, &cells, threads)?;
    for report in [serial, parallel] {
        assert_eq!(
            (
                report.worst_dihedral_element,
                report.worst_radius_ratio_element
            ),
            (worst, worst)
        );
    }
    assert_same_metrics(serial, parallel);
    cells[4][3] = 2;
    cells[SAMPLES_PER_THREAD + 2][3] = 5;
    assert_eq!(
        tet_quality_with_threads(&points, &cells, threads),
        Err(MeshError::InvalidTet { cell: 4 })
    );
    assert_eq!(
        tet_quality(&points, &cells),
        Err(MeshError::InvalidTet { cell: 4 })
    );
    Ok(())
}

#[test]
fn sample_threads_respect_budget_and_work_size() {
    if !cfg!(miri) {
        assert_eq!(SAMPLES_PER_THREAD, 512);
    }
    assert_eq!(sample_threads(0, 8), 1);
    assert_eq!(sample_threads(2 * SAMPLES_PER_THREAD - 1, 8), 1);
    assert_eq!(sample_threads(2 * SAMPLES_PER_THREAD, 8), 2);
    assert_eq!(sample_threads(4096, 3), 3);
    assert_eq!(sample_threads(4096, 1), 1);
}

fn assert_same_metrics(serial: TetQuality, parallel: TetQuality) {
    // atan2 的末位可随实现变化，度数换算后容许约十个机器精度的舍入差。
    let a = serial.min_dihedral_degrees;
    let b = parallel.min_dihedral_degrees;
    for (x, y) in [
        (a.min, b.min),
        (a.p05, b.p05),
        (a.p50, b.p50),
        (a.p95, b.p95),
        (a.max, b.max),
    ] {
        assert!((x - y).abs() <= 16.0 * f64::EPSILON * x.abs());
    }
    assert_eq!(serial.radius_ratio, parallel.radius_ratio);
}

#[test]
fn tagged_cells_are_read_by_index_without_changing_cell_order() -> Result<(), MeshError> {
    struct TaggedCell {
        tag: &'static str,
        tet: Tet,
    }

    let mut points = regular_points().to_vec();
    points.push([0.5, 0.3, 0.001]);
    let cells = [
        TaggedCell {
            tag: "regular",
            tet: [0, 1, 2, 3],
        },
        TaggedCell {
            tag: "sliver",
            tet: [0, 1, 2, 4],
        },
    ];
    let select = |cell: &TaggedCell| {
        assert!(matches!(cell.tag, "regular" | "sliver"));
        cell.tet
    };
    let serial = tet_quality_by(&points, &cells, NonZeroUsize::MIN, select)?;
    let parallel = tet_quality_by(&points, &cells, NonZeroUsize::MIN.saturating_add(2), select)?;
    assert_same_metrics(serial, parallel);
    assert_eq!(parallel.worst_dihedral_element, 1);
    assert_eq!(parallel.worst_radius_ratio_element, 1);
    assert_eq!(serial.worst_dihedral_element, 1);
    assert_eq!(serial.worst_radius_ratio_element, 1);
    Ok(())
}

#[test]
fn normalization_does_not_turn_flat_or_reversed_tets_positive() {
    let origin = [0.; 3];
    let a = [1.; 3];
    // 第一组末点等于两条边之和。第二组底面法向的 z 分量为负，
    // 在同样的共面构造上把 z 增大一个浮点间距，得到反向单元。
    for points in [
        [origin, a, [3., 1., 4.], [4., 2., 5.]],
        [origin, a, [2., 1., 5.], [3., 2., 6.0_f64.next_up()]],
    ] {
        assert_eq!(metrics(points), Err(MeshError::InvalidTet { cell: 0 }));
    }
}

#[test]
fn vanished_positive_volume_is_a_range_error() {
    let points = [[0.; 3], [1., 0., 0.], [0., 1e-170, 0.], [0., 0., 1e-170]];
    assert_eq!(metrics(points), Err(MeshError::NumericRange));
    assert_eq!(
        tet_quality(&points, &[[0, 1, 2, 3]]),
        Err(MeshError::QualityNumericRange { cell: 0 })
    );
}

#[test]
fn tied_cosines_keep_the_smallest_angle() -> Result<(), MeshError> {
    // 顶点在底面内的投影距 y 轴最远。三个底边的二面角余弦均舍入为 1。
    let height = 1e-12;
    let sample = metrics([[0.; 3], [1., 0., 0.], [0., 1., 0.], [0.5, 0.2, height]])?;
    let expected = height.atan2(0.5).to_degrees();
    // 法向归一化和角度换算的舍入误差以相对量衡量。
    assert!((sample.min_dihedral_degrees - expected).abs() < 16. * f64::EPSILON * expected);
    Ok(())
}

#[test]
fn thin_tet_has_representable_normals() -> Result<(), MeshError> {
    let sample = metrics([[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1e-170]])?;
    assert!(sample.min_dihedral_degrees > 0. && sample.min_dihedral_degrees < 1e-166);
    assert!(sample.radius_ratio > 1e169 && sample.radius_ratio < 1e170);
    Ok(())
}

#[test]
fn report_percentiles_use_floor_ranks_with_ties() -> Result<(), MeshError> {
    let mut points = regular_points().to_vec();
    let mut cells = Vec::new();
    let mut sorted = Vec::new();
    for index in 0..24 {
        let mut apex = regular_points()[3];
        apex[2] *= f64::from(1 + index * 17 % 13);
        points.push(apex);
        let cell = [0, 1, 2, index + 4];
        cells.push(cell);
        let sample = metrics(cell.map(|n| points[n as usize]))?;
        sorted.push(sample.radius_ratio);
        sorted.sort_unstable_by(f64::total_cmp);
        let last = sorted.len() - 1;
        let report = tet_quality(&points, &cells)?.radius_ratio;
        assert_eq!(
            [report.p05, report.p50, report.p95],
            [
                sorted[last * 5 / 100],
                sorted[last / 2],
                sorted[last * 95 / 100]
            ]
        );
    }
    Ok(())
}

#[test]
fn range_error_identifies_first_cell_across_blocks() {
    let points = [
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [0.5, 0.5, 1e-160],
    ];
    let valid = [0, 1, 2, 3];
    let thin = [0, 1, 2, 4];
    // 两个分块都提前失败，避免遍历整块，仍经公开入口验证并行首错。
    let mut cells = vec![valid; 2 * SAMPLES_PER_THREAD];
    cells[2] = thin;
    cells[SAMPLES_PER_THREAD] = [0, 1, 2, 99];
    assert_eq!(
        metrics([points[0], points[1], points[2], points[4]]),
        Err(MeshError::NumericRange)
    );
    for threads in [NonZeroUsize::MIN, NonZeroUsize::MIN.saturating_add(3)] {
        assert_eq!(
            tet_quality_with_threads(&points, &cells, threads),
            Err(MeshError::QualityNumericRange { cell: 2 })
        );
    }
}
