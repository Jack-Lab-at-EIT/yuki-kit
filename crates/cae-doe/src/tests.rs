use super::{Design, Error};
use std::collections::BTreeSet;

#[test]
fn mixed_levels_last_factor_fastest() -> Result<(), Error> {
    let design = Design::full_factorial(&[2, 3, 2])?;
    assert_eq!(design.factors(), 3);
    assert_eq!(design.runs(), 12);
    let mut point = [99; 3];
    let mut row = 12;
    for a in (0..2).rev() {
        for b in (0..3).rev() {
            for c in (0..2).rev() {
                row -= 1;
                design.row_into(row, &mut point)?;
                assert_eq!(point, [a, b, c]);
            }
        }
    }
    Ok(())
}

#[test]
fn composite_order() -> Result<(), Error> {
    let design = Design::face_centered(2, 2)?;
    let expected = [
        [0, 0],
        [0, 2],
        [2, 0],
        [2, 2],
        [0, 1],
        [2, 1],
        [1, 0],
        [1, 2],
        [1, 1],
        [1, 1],
    ];
    assert_eq!(design.runs(), expected.len());
    let mut point = [9; 2];
    for (row, values) in expected.iter().enumerate() {
        design.row_into(row, &mut point)?;
        assert_eq!(&point, values);
    }
    Ok(())
}

#[test]
fn pair_order() -> Result<(), Error> {
    let design = Design::box_behnken(3, 1)?;
    let mut point = [0; 3];
    for (row, expected) in [
        [0, 0, 1],
        [0, 2, 1],
        [2, 0, 1],
        [2, 2, 1],
        [0, 1, 0],
        [0, 1, 2],
        [2, 1, 0],
        [2, 1, 2],
        [1, 0, 0],
        [1, 0, 2],
        [1, 2, 0],
        [1, 2, 2],
        [1, 1, 1],
    ]
    .into_iter()
    .enumerate()
    {
        design.row_into(row, &mut point)?;
        assert_eq!(point, expected);
    }
    Ok(())
}

#[test]
fn surface_point_sets() -> Result<(), Error> {
    for (n, pair_runs, composite_runs) in [(3, 12, 14), (4, 24, 24), (5, 40, 42)] {
        for (design, noncenter, active) in [
            (Design::box_behnken(n, 3)?, pair_runs, [2, 2]),
            (Design::face_centered(n, 3)?, composite_runs, [1, n]),
        ] {
            assert_eq!(design.runs(), noncenter + 3);
            let mut seen = BTreeSet::new();
            let mut point = vec![0; n];
            for row in 0..design.runs() {
                design.row_into(row, &mut point)?;
                if row < noncenter {
                    assert!(point.iter().all(|&x| x <= 2));
                    assert!(active.contains(&point.iter().filter(|&&x| x != 1).count()));
                    assert!(seen.insert(point.clone()));
                } else {
                    assert_eq!(point, vec![1; n]);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn invalid_parameters() {
    assert_eq!(Design::full_factorial(&[]).err(), Some(Error::FactorCount));
    for k in [0, 1] {
        assert_eq!(
            Design::full_factorial(&[3, k]).err(),
            Some(Error::TooFewLevels { factor: 1 })
        );
        assert_eq!(Design::face_centered(k, 1).err(), Some(Error::FactorCount));
    }
    for k in [2, 6, usize::MAX] {
        assert_eq!(Design::box_behnken(k, 1).err(), Some(Error::FactorCount));
    }
    for make in [Design::face_centered, Design::box_behnken] {
        assert_eq!(make(3, 0).err(), Some(Error::MissingCenter));
        assert_eq!(make(3, usize::MAX).err(), Some(Error::RunCountOverflow));
    }
    assert_eq!(
        Design::face_centered(usize::BITS as usize, 1).err(),
        Some(Error::RunCountOverflow)
    );
    assert_eq!(
        Design::full_factorial(&[usize::MAX, 2]).err(),
        Some(Error::RunCountOverflow)
    );
}

#[test]
fn extreme_counts_and_atomic_errors() -> Result<(), Error> {
    let design = Design::full_factorial(&[usize::MAX])?;
    let mut point = [0];
    design.row_into(usize::MAX - 1, &mut point)?;
    assert_eq!(point, [usize::MAX - 1]);
    let surface = Design::box_behnken(3, usize::MAX - 12)?;
    let mut point = [9; 3];
    assert_eq!(
        surface.row_into(usize::MAX, &mut point),
        Err(Error::RowOutOfBounds)
    );
    assert_eq!(
        surface.row_into(0, &mut point[..2]),
        Err(Error::OutputLength)
    );
    assert_eq!(point, [9; 3]);
    surface.row_into(usize::MAX - 1, &mut point)?;
    assert_eq!(point, [1; 3]);
    let n = usize::BITS as usize - 1;
    let mut corner = vec![0; n];
    Design::face_centered(n, 1)?.row_into(usize::MAX / 2, &mut corner)?;
    assert_eq!(corner, vec![2; n]);
    Ok(())
}

#[test]
fn binary_levels_match_numeric_order() -> Result<(), Error> {
    let design = Design::full_factorial(&[2; 6])?;
    let mut points = [0; 64 * 6];
    design.rows_into(0, &mut points)?;
    for (index, point) in points.as_chunks::<6>().0.iter().enumerate() {
        assert!(point.iter().all(|&x| x < 2));
        assert_eq!(point.iter().fold(0, |acc, x| acc * 2 + x), index);
    }
    Ok(())
}

#[test]
fn batches_preserve_order_across_boundaries() -> Result<(), Error> {
    for design in [
        Design::full_factorial(&[2, 3, 4])?,
        Design::full_factorial(&[2; 3])?,
        Design::face_centered(3, 2)?,
        Design::box_behnken(3, 2)?,
    ] {
        let mut points = vec![99; (design.runs() - 1) * 3];
        design.rows_into(1, &mut points)?;
        for (i, actual) in points.as_chunks::<3>().0.iter().enumerate() {
            let mut expected = [0; 3];
            design.row_into(i + 1, &mut expected)?;
            assert_eq!(*actual, expected);
        }
        design.rows_into(design.runs(), &mut [])?;
        assert_eq!(
            design.rows_into(design.runs() + 1, &mut []),
            Err(Error::RowOutOfBounds)
        );
        let mut short = [9; 5];
        assert_eq!(design.rows_into(0, &mut short), Err(Error::OutputLength));
        assert_eq!(short, [9; 5]);
    }
    let huge = Design::full_factorial(&[usize::MAX])?;
    let mut out = [9; 2];
    assert_eq!(
        huge.rows_into(usize::MAX - 1, &mut out),
        Err(Error::RowOutOfBounds)
    );
    assert_eq!(out, [9; 2]);
    huge.rows_into(usize::MAX - 2, &mut out)?;
    assert_eq!(out, [usize::MAX - 2, usize::MAX - 1]);
    Ok(())
}

#[test]
fn pair_batches_clip_partial_groups_and_large_center_ranges() -> Result<(), Error> {
    for factors in 3..=5 {
        let d = Design::box_behnken(factors, 3)?;
        let mut expected = vec![0; d.runs() * factors];
        for (i, row) in expected.chunks_exact_mut(factors).enumerate() {
            d.row_into(i, row)?;
        }
        for (start, count) in [
            (0, d.runs()),
            (2, 3),
            (3, 7),
            (d.runs() - 4, 3),
            (d.runs() - 2, 2),
            (1, 0),
        ] {
            let mut out = vec![9; count * factors];
            d.rows_into(start, &mut out)?;
            assert_eq!(out, &expected[start * factors..(start + count) * factors]);
        }
    }
    let d = Design::box_behnken(5, usize::MAX - 40)?;
    let mut centers = [9; 10];
    d.rows_into(usize::MAX - 2, &mut centers)?;
    assert_eq!(centers, [1; 10]);
    Ok(())
}

#[test]
fn composite_batches_cross_corners_axes_and_centers() -> Result<(), Error> {
    let design = Design::face_centered(4, usize::MAX - 24)?;
    let mut batch = [9; 16];
    for start in [0, 14, 17, 22, usize::MAX - 4] {
        design.rows_into(start, &mut batch)?;
        for (i, point) in batch.as_chunks::<4>().0.iter().enumerate() {
            let mut expected = [0; 4];
            design.row_into(start + i, &mut expected)?;
            assert_eq!(*point, expected);
        }
    }
    Ok(())
}

#[test]
fn factorial_rows_keep_values_order_and_length() -> Result<(), Error> {
    let columns: &[&[i32]] = &[&[8, -2], &[4, 4, 9], &[2, 1]];
    let mut rows = super::factorial_rows(columns)?;
    assert_eq!(rows.len(), 12);
    assert_eq!(rows.next(), Some(vec![8, 4, 2]));
    assert_eq!(rows.nth(3), Some(vec![8, 9, 2]));
    assert_eq!(rows.len(), 7);
    assert_eq!(rows.last(), Some(vec![-2, 9, 1]));
    let binary: &[&[f64]] = &[&[-0., 0.], &[3., -2.]];
    let actual: Vec<_> = super::factorial_rows(binary)?
        .map(|row| (row[0].to_bits(), row[1]))
        .collect();
    assert_eq!(
        actual,
        [
            ((-0_f64).to_bits(), 3.),
            ((-0_f64).to_bits(), -2.),
            (0, 3.),
            (0, -2.)
        ]
    );
    Ok(())
}

#[test]
fn factorial_rows_validate_before_iteration() {
    assert_eq!(
        super::factorial_rows::<u8>(&[]).err(),
        Some(Error::FactorCount)
    );
    assert_eq!(
        super::factorial_rows(&[&[0, 1][..], &[2], &[]]).err(),
        Some(Error::TooFewLevels { factor: 1 })
    );
    let mut levels = [&[0, 1][..]; usize::BITS as usize + 1];
    // 按列依次校验，前缀已溢出时不再报告后续的空列。
    levels[usize::BITS as usize] = &[];
    assert_eq!(
        super::factorial_rows(&levels).err(),
        Some(Error::RunCountOverflow)
    );
}
