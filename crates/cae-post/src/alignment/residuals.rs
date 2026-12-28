use super::{Error, Fit, Frame, Vector};
use std::num::NonZeroUsize;

const MAX_WORKERS: usize = 8;
// 残差只需单次遍历，需较大批次才能摊薄初始化输出和启动线程的开销。
const MIN_CHUNK: usize = if cfg!(all(test, miri)) { 16 } else { 32_768 };

impl Fit {
    /// 按输入顺序扣除整体运动，与 [Self::residuals] 逐位一致。
    /// 线程预算包含调用线程，小批次或工作线程启动失败时串行计算。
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
        let workers = threads.get().min(MAX_WORKERS).min(points.len() / MIN_CHUNK);
        if workers > 1
            && points.len() >= 4 * MIN_CHUNK
            && points.len() == displacements.len()
            && let Some(out) =
                self.parallel_residuals(points, displacements, frame, workers, |_| true)
        {
            return Ok(out);
        }
        // 任一块出现非有限结果时，复用串行路径恢复首错及原始下标。
        self.residuals(points, displacements, frame)
    }

    fn parallel_residuals(
        &self,
        points: &[Vector],
        displacements: &[Vector],
        frame: Frame,
        workers: usize,
        can_spawn: impl Fn(usize) -> bool,
    ) -> Option<Vec<Vector>> {
        let mut output = vec![[0.; 3]; points.len()];
        let mut valid = [false; MAX_WORKERS];
        let width = points.len().div_ceil(workers);
        let run = |start: usize, out: &mut [Vector]| {
            let mut ok = true;
            for ((&p, &u), slot) in points[start..].iter().zip(&displacements[start..]).zip(out) {
                let v = self.residual_vector(p, u, frame);
                ok &= v.into_iter().all(f64::is_finite);
                *slot = v;
            }
            ok
        };
        std::thread::scope(|scope| {
            for (i, (part, ok)) in output.chunks_mut(width).zip(&mut valid).enumerate() {
                let job = &run;
                if i + 1 == workers {
                    *ok = run(i * width, part);
                } else if !can_spawn(i)
                    || std::thread::Builder::new()
                        .spawn_scoped(scope, move || *ok = job(i * width, part))
                        .is_err()
                {
                    return;
                }
            }
        });
        valid[..workers].iter().all(|&ok| ok).then_some(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alignment::{Mode, fit};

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
            for (a, b) in batch.iter().zip(serial) {
                assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits));
            }
        }
        let frame = Frame::Deformed;
        assert!(
            motion
                .parallel_residuals(&points, &shifts, frame, 4, |i| i < 1)
                .is_none()
        );
        let batch = |p: &[Vector], u: &[Vector]| motion.residuals_with_threads(p, u, frame, budget);
        assert_eq!(batch(&points, &shifts[1..]), Err(Error::LengthMismatch));
        let index = 2 * MIN_CHUNK + 7;
        shifts[n - 1][1] = f64::INFINITY;
        shifts[index][2] = f64::NAN;
        assert_eq!(batch(&points, &shifts), Err(Error::InvalidSample { index }));
        points[1][0] = f64::MAX;
        assert_eq!(batch(&points, &shifts), Err(Error::NumericRange));
        Ok(())
    }
}
