//! 分量、单元标签和外表面场之间的索引对应关系。
use cae_mesh::{
    MeshError,
    boundary::boundary_faces_by,
    paths::face_components_by,
    surface::SurfaceWeights,
    volume::{cell_volumes_by, component_seeds_by},
};

#[test]
fn interleaved_components_keep_sources_and_weights() -> Result<(), MeshError> {
    // 两个共底四面体夹着一个独立单元。下方单元的体积是上方的两倍。
    let points = [
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [0., 0., -2.],
        [4., 0., 0.],
        [5., 0., 0.],
        [4., 1., 0.],
        [4., 0., 1.],
        [9., 0., 0.], // 未被任何单元引用。
    ];
    let cells = [([0, 1, 2, 3], 6.), ([5, 6, 7, 8], 12.), ([0, 2, 1, 4], 6.)];
    let volumes = cell_volumes_by(&points, &cells, |c| c.0)?;
    assert_eq!(volumes, [1. / 6., 1. / 6., 1. / 3.]);
    let labels = face_components_by(&points, &cells, |c| c.0)?;
    assert_eq!(labels, [0, 1, 0]);
    let seeds = component_seeds_by(&points, &cells, |c| c.0)?;
    assert_eq!(seeds.len(), 2);
    assert_eq!(seeds[0].centroid, [0.25, 0.25, -0.5]);
    assert_eq!(seeds[1].centroid, [4.25, 0.25, 0.25]);
    for (label, seed) in seeds.iter().enumerate() {
        assert_eq!(labels[seed.cell], label);
        assert_eq!(volumes[seed.cell], seed.volume);
    }
    let faces = boundary_faces_by(&points, &cells, |c| c.0)?;
    let triangles: Vec<_> = faces.iter().map(|face| face.nodes).collect();
    let values: Vec<_> = faces.iter().map(|face| cells[face.cell].1).collect();
    let weights = SurfaceWeights::new(&points, &triangles)?;
    let nodal = weights.average_to_points(&values)?;
    assert_eq!(nodal.len(), points.len());
    assert!(nodal[9].is_nan());
    // 面积中含无理数，分子和分母分别舍入后，常量场也可能相差一个浮点间距。
    for (node, value) in nodal[..9].iter().enumerate() {
        let expected = if node < 5 { 6. } else { 12. };
        assert!((value - expected).abs() <= 4. * f64::EPSILON * expected);
    }
    let shares = weights.point_areas()?;
    assert_eq!(shares[9], 0.);
    let area = weights.areas().iter().sum::<f64>();
    assert!((shares.iter().sum::<f64>() - area).abs() < area * 1e-14);
    // 未引用的节点没有场值，积分时须跳过，避免零乘 NaN。
    let integral = shares
        .iter()
        .zip(nodal.iter())
        .filter(|(a, _)| **a > 0.)
        .map(|(a, v)| a * v)
        .sum::<f64>();
    let face_integral = weights
        .areas()
        .iter()
        .zip(values)
        .map(|(a, v)| a * v)
        .sum::<f64>();
    assert!((integral - face_integral).abs() < face_integral * 1e-14);
    assert!((weights.mean(&nodal)?.ok_or(MeshError::EmptyMesh)? - integral / area).abs() < 1e-13);
    Ok(())
}

#[test]
fn equal_volumes_keep_the_first_cell_and_invalid_pairing_is_rejected() -> Result<(), MeshError> {
    let points = [
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [0., 0., -1.],
    ];
    let top = [0, 1, 2, 3];
    let bottom = [0, 2, 1, 4];
    for (cells, z) in [([top, bottom], 0.25), ([bottom, top], -0.25)] {
        let seeds = component_seeds_by(&points, &cells, |c| *c)?;
        assert_eq!(seeds.len(), 1);
        assert_eq!(seeds[0].cell, 0);
        assert_eq!(seeds[0].centroid[2], z);
    }
    assert!(matches!(
        component_seeds_by(&points, &[top, top], |c| *c),
        Err(MeshError::InvalidIncidence { .. })
    ));
    Ok(())
}

#[test]
fn shared_faces_across_cell_blocks_keep_the_first_owner() -> Result<(), MeshError> {
    // 分离的单位四面体之后追加一个与首单元共底的单元，跨段回查首个面。
    let mut points = Vec::new();
    let mut cells = Vec::new();
    for i in 0..6144_u32 {
        let x = f64::from(i) * 2.;
        let a = i * 4;
        points.extend([[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.], [x, 0., 1.]]);
        cells.push([a, a + 1, a + 2, a + 3]);
    }
    cells.push([0, 2, 1, points.len() as u32]);
    points.push([0., 0., -1.]);
    let faces = boundary_faces_by(&points, &cells, |c| *c)?;
    assert_eq!(faces.len(), cells.len() * 4 - 2);
    assert!(
        faces
            .iter()
            .all(|f| !matches!(f.cell, 0 | 6144) || f.side != 3)
    );
    let labels = face_components_by(&points, &cells, |c| *c)?;
    assert_eq!(labels[6144], labels[0]);
    assert_ne!(labels[6143], labels[0]);
    cells.push(cells[0]);
    assert_eq!(
        boundary_faces_by(&points, &cells, |c| *c),
        Err(MeshError::InvalidIncidence { face: [1, 2, 3] })
    );
    Ok(())
}
