use super::{Error, Fit, Frame, Vector};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};

const MAX_WORKERS: usize = 8;
const TILE: usize = 512;
// 每点残差计算量小，需较大批次才能摊薄初始化输出和启动线程的开销。
const MIN_CHUNK: usize = if cfg!(all(test, miri)) { 16 } else { 32_768 };

fn worker_count(len: usize, threads: NonZeroUsize) -> usize {
    if len < 4 * MIN_CHUNK {
        return 1;
    }
    threads.get().min(MAX_WORKERS).min(len / MIN_CHUNK)
}

// 另两轴均小于主轴的 2⁻³² 时，平方和相对主轴平方的增量小于 2⁻⁶³，
// 模长舍入到主轴绝对值。严格比较也让阈值下溢为零时走 hypot。
#[inline(always)]
fn axial_norm([x, y, z]: Vector) -> Option<f64> {
    let dominant = |a: f64, b: f64, c: f64| {
        let limit = a.abs() * (1. / 4_294_967_296.);
        (b.abs() < limit) & (c.abs() < limit)
    };
    if dominant(z, x, y) {
        Some(z.abs())
    } else if dominant(x, y, z) {
        Some(x.abs())
    } else if dominant(y, z, x) {
        Some(y.abs())
    } else {
        None
    }
}

impl Fit {
    /// 按输入顺序扣除整体运动，与 [Self::residuals] 逐位一致。
    /// 线程预算包含调用线程，小批次串行计算，启动失败时由已有线程接手。
    ///
    /// # Errors
    /// 与 [Self::residuals] 相同，按输入顺序报告首个错误。
    #[inline]
    pub fn residuals_with_threads(
        &self,
        points: &[Vector],
        displacements: &[Vector],
        frame: Frame,
        threads: NonZeroUsize,
    ) -> Result<Vec<Vector>, Error> {
        let workers = worker_count(points.len(), threads);
        if workers > 1 && points.len() == displacements.len() {
            return self.parallel_residuals(points, displacements, frame, workers, |_| true);
        }
        self.residuals(points, displacements, frame)
    }

    /// 按输入顺序返回残差向量和它们在指定坐标系中的欧氏模长。
    ///
    /// 模长通常按 `x.hypot(y).hypot(z)` 计算。接近单轴且其余分量
    /// 不影响舍入时可直接取主轴绝对值。预算包含调用线程，分块与
    /// [Self::residuals_with_threads] 相同。线程启动失败时其余线程接手。
    ///
    /// # Errors
    /// 长度不一致返回 [Error::LengthMismatch]。按输入顺序返回首个样本错误，
    /// 残差或模长超出有限范围返回 [Error::NumericRange]。
    pub fn residuals_and_norms_with_threads(
        &self,
        points: &[Vector],
        displacements: &[Vector],
        frame: Frame,
        threads: NonZeroUsize,
    ) -> Result<(Vec<Vector>, Vec<f64>), Error> {
        if points.len() != displacements.len() {
            return Err(Error::LengthMismatch);
        }
        let workers = worker_count(points.len(), threads);
        let mut vectors = vec![[0.; 3]; points.len()];
        let mut norms = vec![0.; points.len()];
        // 每块遇到第一个非有限模长即可停止。所有工作完成后取最小的原始下标。
        let first_error = AtomicUsize::new(points.len());
        let fill = |start: usize, output: &mut [Vector], lengths: &mut [f64]| {
            // 先连续写一小段向量，再就近求模长，避免逐点调用 hypot 打断矩阵运算。
            for (i, (out, lens)) in output
                .chunks_mut(TILE)
                .zip(lengths.chunks_mut(TILE))
                .enumerate()
            {
                let base = start + i * TILE;
                for ((&p, &u), slot) in points[base..]
                    .iter()
                    .zip(&displacements[base..])
                    .zip(&mut *out)
                {
                    *slot = self.residual_vector(p, u, frame);
                }
                // 首项只选择是否尝试捷径，段内每个向量都独立核对。
                let axial = axial_norm(out[0]).is_some();
                for (offset, (&v @ [x, y, z], norm)) in out.iter().zip(lens).enumerate() {
                    *norm = if axial && let Some(length) = axial_norm(v) {
                        length
                    } else {
                        x.hypot(y).hypot(z)
                    };
                    if !norm.is_finite() {
                        first_error.fetch_min(base + offset, Ordering::Relaxed);
                        return;
                    }
                }
            }
        };
        if workers < 2 {
            fill(0, &mut vectors, &mut norms);
        } else {
            let width = points.len().div_ceil(workers * 4);
            super::dispatch(
                workers,
                vectors
                    .chunks_mut(width)
                    .zip(norms.chunks_mut(width))
                    .enumerate(),
                |(i, (out, lens))| fill(i * width, out, lens),
                |_| true,
            );
        }
        let i = first_error.into_inner();
        if i < points.len() {
            super::check_sample(points[i], displacements[i], i)?;
            return Err(Error::NumericRange);
        }
        Ok((vectors, norms))
    }

    fn parallel_residuals(
        &self,
        points: &[Vector],
        displacements: &[Vector],
        frame: Frame,
        workers: usize,
        can_spawn: impl Fn(usize) -> bool,
    ) -> Result<Vec<Vector>, Error> {
        let mut output = vec![[0.; 3]; points.len()];
        let first_error = AtomicUsize::new(points.len());
        // 将每份额度对应的工作拆为四段，让先完成的线程接手更多区间。
        let width = points.len().div_ceil(workers * 4);
        let run = |start: usize, out: &mut [Vector]| {
            // 变形系无需回转，先连续写出再批量检查，可让编译器分别向量化两段运算。
            // 参考系保留单遍计算，免去额外读取。
            if frame == Frame::Deformed {
                for (i, out) in out.chunks_mut(TILE).enumerate() {
                    let base = start + i * TILE;
                    for ((&p, &u), slot) in points[base..]
                        .iter()
                        .zip(&displacements[base..])
                        .zip(&mut *out)
                    {
                        *slot = self.residual_vector(p, u, Frame::Deformed);
                    }
                    let finite = out
                        .as_flattened()
                        .iter()
                        .fold(true, |ok, x| ok & x.is_finite());
                    if !finite {
                        return false;
                    }
                }
                return true;
            }
            let mut ok = true;
            for ((&p, &u), slot) in points[start..].iter().zip(&displacements[start..]).zip(out) {
                let v = self.residual_vector(p, u, frame);
                ok &= v.into_iter().all(f64::is_finite);
                *slot = v;
            }
            ok
        };
        super::dispatch(
            workers,
            output.chunks_mut(width).enumerate(),
            |(i, part)| {
                // 只在出错段定位首个非有限向量，避免重新分配并串行重算全部残差。
                if !run(i * width, part)
                    && let Some(offset) = part
                        .iter()
                        .position(|v| !v.iter().copied().all(f64::is_finite))
                {
                    first_error.fetch_min(i * width + offset, Ordering::Relaxed);
                }
            },
            can_spawn,
        );
        let i = first_error.into_inner();
        if i < points.len() {
            super::check_sample(points[i], displacements[i], i)?;
            return Err(Error::NumericRange);
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alignment::{Mode, fit};

    #[test]
    fn axial_norm_checks_each_vector_and_falls_back_at_the_boundary() -> Result<(), Error> {
        let limit = 1_f64 / 4_294_967_296.;
        let small = limit.next_down();
        for v in [
            [-1., small, small],
            [small, 1., -small],
            [small, -small, -1.],
        ] {
            assert_eq!(axial_norm(v), Some(1.));
        }
        assert_eq!(axial_norm([f64::MAX, 1., 0.]), Some(f64::MAX));
        assert_eq!(axial_norm([limit, 0., 1.]), None);
        assert_eq!(axial_norm([f64::NAN, 0., 1.]), None);
        assert_eq!(axial_norm([0., f64::from_bits(1), 0.]), None);

        let tetra = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let fit = fit(&tetra, &[[0.; 3]; 4], None, Mode::Rigid)?;
        let mut shifts = vec![[0., small, -1.]; 515];
        shifts[1] = [3., 4., 12.];
        shifts[512] = [3., 4., 0.];
        shifts[513] = [f64::MAX / 2., 1., 0.];
        let points = vec![[0.; 3]; shifts.len()];
        for frame in [Frame::Reference, Frame::Deformed] {
            let (vectors, norms) =
                fit.residuals_and_norms_with_threads(&points, &shifts, frame, NonZeroUsize::MIN)?;
            assert_eq!(vectors.len(), shifts.len());
            assert_eq!(norms.len(), shifts.len());
            // 用恒等变换下的解析长度作参照，避免两次独立的 hypot 舍入相互叠加。
            for (i, length) in norms.into_iter().enumerate() {
                let expected = match i {
                    1 => 13.,
                    512 => 5.,
                    513 => f64::MAX / 2.,
                    _ => 1.,
                };
                assert!((length - expected).abs() <= 1e-12 * expected);
            }
        }
        shifts[514][0] = f64::NAN;
        assert_eq!(
            fit.residuals_and_norms_with_threads(
                &points,
                &shifts,
                Frame::Deformed,
                NonZeroUsize::MIN,
            ),
            Err(Error::InvalidSample { index: 514 })
        );
        Ok(())
    }

    #[test]
    fn paired_outputs_keep_order_and_report_the_first_failed_norm() -> Result<(), Error> {
        let tetra = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let motion = fit(&tetra, &[[0.; 3]; 4], None, Mode::Rigid)?;
        let n = MIN_CHUNK * 4 + 3;
        let points = vec![[0.; 3]; n];
        let mut shifts: Vec<_> = (0..n).map(|i| [i as f64, -4., 3.]).collect();
        let batch = |u: &[Vector]| {
            motion.residuals_and_norms_with_threads(&points, u, Frame::Deformed, NonZeroUsize::MAX)
        };
        let empty = motion.residuals_and_norms_with_threads(
            &[],
            &[],
            Frame::Reference,
            NonZeroUsize::MAX,
        )?;
        assert!(empty.0.is_empty() && empty.1.is_empty());
        assert_eq!(batch(&shifts[1..]), Err(Error::LengthMismatch));
        let (vectors, norms) = batch(&shifts)?;
        assert_eq!(vectors.len(), n);
        for (v, expected) in
            vectors
                .into_iter()
                .zip(motion.residuals(&points, &shifts, Frame::Deformed)?)
        {
            assert_eq!(v.map(f64::to_bits), expected.map(f64::to_bits));
        }
        assert_eq!(norms.len(), n);
        for (i, norm) in norms.into_iter().enumerate() {
            // 两次 hypot 的舍入依赖平台，按相对误差核对解析模长。
            let expected = (i as f64).hypot(5.);
            assert!((norm - expected).abs() <= 1e-12 * expected);
        }
        // 平方会溢出，模长仍可表示。
        let large = [[3e200, 4e200, 0.]];
        let (_, lengths) = motion.residuals_and_norms_with_threads(
            &points[..1],
            &large,
            Frame::Deformed,
            NonZeroUsize::MIN,
        )?;
        assert!((lengths[0] / 5e200 - 1.).abs() < 1e-12);
        // 单个分量可表示，模长溢出。更早的输入错误优先于溢出。
        shifts[n - 1][2] = f64::NAN;
        shifts[MIN_CHUNK] = [f64::MAX, f64::MAX, 0.];
        assert_eq!(batch(&shifts), Err(Error::NumericRange));
        shifts[1][1] = f64::INFINITY;
        assert_eq!(batch(&shifts), Err(Error::InvalidSample { index: 1 }));
        Ok(())
    }

    #[test]
    fn parallel_residuals_preserve_bits_and_first_error() -> Result<(), Error> {
        // 无量纲参考四面体绕 z 轴旋转 90° 并放大四倍。
        let tetra = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let motion = fit(
            &tetra,
            &tetra.map(|[x, y, z]| [-4. * y - x, 4. * x - y, 3. * z]),
            None,
            Mode::Similarity,
        )?;
        let n = MIN_CHUNK * 4 + 3;
        let mut points: Vec<_> = (0..n).map(|i| [i as f64, -0., (i % 7) as f64]).collect();
        let mut shifts = vec![[1., -2., 0.]; n];
        let budget = NonZeroUsize::MAX;
        for frame in [Frame::Deformed, Frame::Reference] {
            let serial = motion.residuals(&points, &shifts, frame)?;
            let batch = motion.residuals_with_threads(&points, &shifts, frame, budget)?;
            assert_eq!(batch.len(), n);
            let (vectors, norms) =
                motion.residuals_and_norms_with_threads(&points, &shifts, frame, budget)?;
            assert_eq!((vectors.len(), norms.len()), (n, n));
            for ((v, length), expected) in vectors.into_iter().zip(norms).zip(&serial) {
                assert_eq!(v.map(f64::to_bits), expected.map(f64::to_bits));
                let [x, y, z] = v;
                let expected = x.hypot(y).hypot(z);
                assert!((length - expected).abs() <= 1e-12 * expected);
            }
            for (a, b) in batch.iter().zip(serial) {
                assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits));
            }
        }
        let frame = Frame::Deformed;
        let expected = motion.residuals(&points, &shifts, frame)?;
        for limit in [0, 1] {
            let actual = motion.parallel_residuals(&points, &shifts, frame, 4, |i| i < limit);
            assert_eq!(actual.as_ref(), Ok(&expected));
        }
        let batch = |p: &[Vector], u: &[Vector]| motion.residuals_with_threads(p, u, frame, budget);
        assert_eq!(batch(&points, &shifts[1..]), Err(Error::LengthMismatch));
        let index = 2 * MIN_CHUNK + 7;
        shifts[n - 1][1] = f64::INFINITY;
        shifts[index][2] = f64::NAN;
        assert_eq!(batch(&points, &shifts), Err(Error::InvalidSample { index }));
        // 前一段只有数值越界，同段更早的无效输入仍须优先报告。
        points[1][0] = f64::MAX;
        assert_eq!(batch(&points, &shifts), Err(Error::NumericRange));
        shifts[0][2] = f64::NAN;
        for frame in [Frame::Deformed, Frame::Reference] {
            assert_eq!(
                motion.parallel_residuals(&points, &shifts, frame, 4, |_| false),
                Err(Error::InvalidSample { index: 0 })
            );
        }
        Ok(())
    }
}
