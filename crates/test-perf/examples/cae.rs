//! 五库合成输入的端到端调用耗时。工作区根目录运行
//! `cargo run --release --locked -p test-perf --example cae`。
use cae_doe::pareto::{Direction, ranks};
use cae_fit::diagnostics::lack_of_fit;
use cae_material::PropertyTable;
use cae_mesh::quality::tet_quality;
use cae_post::distribution::{histogram, quantiles};
use std::{error::Error, fmt::Debug, hint::black_box, num::NonZeroUsize};
use test_perf::{Timer, bench};

fn run<T, E: Debug>(name: &str, iterations: usize, mut operation: impl FnMut() -> Result<T, E>) {
    let Some(n) = NonZeroUsize::new(iterations) else {
        panic!("empty batch for {name}");
    };
    let report = bench(n, || match operation() {
        Ok(value) => value,
        Err(err) => panic!("{name} failed: {err:?}"),
    });
    println!(
        "{name:<24} {iterations:>8} {:>14.2} {:>14.2}",
        report.median_ns, report.p95_ns
    );
}

fn main() -> Result<(), Box<dyn Error>> {
    let timer = Timer::new();
    {
        let _suite = timer.scope();
        println!(
            "{:<24} {:>8} {:>14} {:>14}",
            "case", "batch", "median_ns", "p95_ns"
        );
        pareto()?;
        samples()?;
        integral()?;
        mesh()?;
    }
    println!(
        "suite (including setup and checks) {:?}",
        timer.stats().total
    );
    Ok(())
}

fn pareto() -> Result<(), Box<dyn Error>> {
    let mut x = 37_u64;
    let points: Vec<_> = (0..2048 * 3)
        .map(|_| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            (x >> 33) as f64
        })
        .collect();
    let directions = [Direction::Minimize; 3];
    let op = || ranks(black_box(&points), black_box(&directions));
    let tiers = op()?;
    // 用按字典序逐行检查所有前序点的结果校验层号及原行序。
    assert_eq!(tiers.len(), 2048);
    assert_eq!(
        tiers
            .iter()
            .enumerate()
            .map(|(i, r)| (i + 1) * r)
            .sum::<usize>(),
        19_220_350
    );
    run("doe/ranks", 2, op);
    Ok(())
}

fn samples() -> Result<(), Box<dyn Error>> {
    const N: usize = 32_768;
    let data: Vec<_> = (0..N).map(|i| ((137 * i) % 1009) as f64).collect();
    let groups: Vec<_> = (0..N).map(|i| i % 32).collect();
    let mean = data.iter().sum::<f64>() / N as f64;
    let fitted = vec![mean; N];
    let fit = || lack_of_fit(black_box(&data), black_box(&fitted), black_box(&groups), 1);
    let result = fit()?;
    assert_eq!((result.pure_error_df, result.lack_of_fit_df), (N - 32, 31));
    let total = data.iter().map(|&y| (y - mean) * (y - mean)).sum::<f64>();
    // 直接求和最多累加 N 次，按该误差量级核对平方和分解。
    assert!(
        (total - result.pure_error_ss - result.lack_of_fit_ss).abs()
            <= total * N as f64 * f64::EPSILON
    );
    run("fit/lack_of_fit", 8, fit);

    let probabilities = [0.05, 0.25, 0.5, 0.75, 0.95];
    let quant = || quantiles(black_box(&data), black_box(&probabilities));
    assert_eq!(quant()?, [50., 252., 504., 756., 958.]);
    run("post/quantiles", 8, quant);

    let edges = (0..=64).map(|i| f64::from(i * 16)).collect::<Vec<_>>();
    let hist = || histogram(black_box(&data), black_box(&edges));
    let mut expected = [0; 64];
    for &y in &data {
        expected[y as usize / 16] += 1;
    }
    let actual = hist()?;
    assert_eq!((actual.underflow, actual.overflow), (0, 0));
    assert_eq!(actual.counts, expected);
    run("post/histogram", 16, hist);
    Ok(())
}

fn integral() -> Result<(), Box<dyn Error>> {
    let knots = std::array::from_fn::<_, 64, _>(|i| 260. + 5. * i as f64);
    let values = std::array::from_fn::<_, 64, _>(|i| 1000. + (137 * i % 256) as f64);
    let table = PropertyTable::new(&knots, &values)?;
    let op = |i: usize| {
        let t = black_box(270. + 5. * i as f64);
        black_box(&table).integral(t + 1., t + 2.)
    };
    for i in 0..64 {
        // 表外按末值延拓，表内宽度为 1 K 的线性段积分等于中点值。
        let y = table.value(271.5 + 5. * i as f64)?;
        assert!((op(i)? - y).abs() <= 2. * f64::EPSILON * y);
    }
    let mut i = 0;
    run("material/integral", 65_536, || {
        let area = op(i);
        i = (i + 1) % 64;
        area
    });
    Ok(())
}

fn mesh() -> Result<(), Box<dyn Error>> {
    let mut points = Vec::new();
    let mut cells = Vec::new();
    for i in 0..32_768_u32 {
        let x = f64::from(2 * i);
        points.extend([[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.], [x, 0., 1.]]);
        cells.push([0, 1, 2, 3].map(|j| 4 * i + j));
    }
    let op = || tet_quality(black_box(&points), black_box(&cells));
    let report = op()?;
    assert_eq!(
        (
            report.worst_dihedral_element,
            report.worst_radius_ratio_element
        ),
        (0, 0)
    );
    let angle = report.min_dihedral_degrees;
    assert_eq!(angle.min, angle.max);
    // 斜面与三个坐标面所成内二面角的余弦均为 1/√3，给归一化和反三角舍入留余量。
    assert!((angle.min - (1. / 3_f64.sqrt()).acos().to_degrees()).abs() < 1e-12);
    run("mesh/tet_quality", 1, op);
    Ok(())
}
