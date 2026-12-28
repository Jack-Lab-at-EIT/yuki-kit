//! 带列主元的 Householder QR。分解期间按列连续存储，求解时复用薄 Q。
use crate::{CompensatedSum, Error, compensated_sum, reserve};

/// 满列秩设计矩阵的分解。可对同一组样本重复拟合不同标量响应。
pub struct LeastSquares {
    rows: usize,
    scale: f64,
    q: Vec<f64>,
    regular_q: bool,
    r: Vec<f64>,
    order: Vec<usize>,
}

// R 按列只存上三角。列数的平方不超过输入切片长度。
fn column_start(j: usize) -> usize {
    j * (j + 1) / 2
}

// 两列共享一个向量，独立补偿累加，保持每列原有的运算顺序。
#[inline]
fn dot_pair(v: &[f64], a: &[f64], b: &[f64]) -> (f64, f64) {
    let mut x = CompensatedSum::default();
    let mut y = CompensatedSum::default();
    for ((&value, &u), &w) in v.iter().zip(a).zip(b) {
        x.add(value * u);
        y.add(value * w);
    }
    (x.total(), y.total())
}

// 反射向量首分量隐含为 1。首槽直接保存 1−τ，避免 τ 接近 1 时丢掉小分量。
#[inline]
fn reflect_head(v: &[f64], column: &mut [f64], tail: f64) -> f64 {
    let tau = 1. - v[0];
    let amount = tau * (column[0] + tail);
    column[0] = v[0] * column[0] - tau * tail;
    amount
}

// 正向消元在写回时重算尾部平方和，不从旧范数中相减。每列按原行序累加，
// 严格大于才更新，保留并列时的首列。反向生成薄 Q 时省去选主元的计算。
fn reflect_columns<const PIVOT: bool>(v: &[f64], right: &mut [f64], rows: usize) -> (usize, f64) {
    let k = rows - v.len();
    let mut best = (k + 1, 0.);
    let mut consider = |j, norm2| {
        if PIVOT && norm2 > best.1 {
            best = (j, norm2);
        }
    };
    let mut cols = (k + 1..).zip(right.chunks_exact_mut(rows));
    while let Some((i, col)) = cols.next() {
        let a = &mut col[k..];
        if let Some((j, second)) = cols.next() {
            let b = &mut second[k..];
            let (u, w) = dot_pair(&v[1..], &a[1..], &b[1..]);
            let x = reflect_head(v, a, u);
            let y = reflect_head(v, b, w);
            let (mut norm_a, mut norm_b) = (0., 0.);
            for ((&h, p), q) in v[1..].iter().zip(&mut a[1..]).zip(&mut b[1..]) {
                *p -= x * h;
                *q -= y * h;
                if PIVOT {
                    norm_a += *p * *p;
                    norm_b += *q * *q;
                }
            }
            consider(i, norm_a);
            consider(j, norm_b);
        } else {
            let tail = compensated_sum(v[1..].iter().zip(&a[1..]).map(|(x, y)| x * y));
            let x = reflect_head(v, a, tail);
            let mut norm2 = 0.;
            for (&h, p) in v[1..].iter().zip(&mut a[1..]) {
                *p -= x * h;
                if PIVOT {
                    norm2 += *p * *p;
                }
            }
            consider(i, norm2);
        }
    }
    best
}

// 对有限因子的绝对值位序检查开区间 (0, √MIN_POSITIVE)。
// 两端同时减一，零回绕到最大整数，正负零都可通过。
fn regular_magnitude(bits: u64) -> bool {
    bits.wrapping_sub(1) >= f64::MIN_POSITIVE.sqrt().to_bits() - 1
}

fn peak_magnitude(values: &[f64]) -> Result<f64, usize> {
    magnitude_range::<false>(values).map(|v| v.0)
}

// 清除符号后，位序等于非负数值序。响应同时检查投影因子的量级，
// 设计矩阵只取峰值。仅当峰值为无穷或 NaN 时回查首个非法位置。
fn magnitude_range<const CHECK: bool>(values: &[f64]) -> Result<(f64, bool), usize> {
    let mut regular = true;
    // 限制非法输入的额外扫描范围，避免首项出错时仍读取整个矩阵。
    const BLOCK: usize = 1024;
    let mut peak = 0;
    for (block, chunk) in values.chunks(BLOCK).enumerate() {
        let mut bits = 0;
        for x in chunk {
            let u = x.abs().to_bits();
            bits = bits.max(u);
            if CHECK {
                regular &= regular_magnitude(u);
            }
        }
        if bits >= f64::INFINITY.to_bits()
            && let Some(index) = chunk.iter().position(|x| !x.is_finite())
        {
            return Err(block * BLOCK + index);
        }
        peak = peak.max(bits);
    }
    Ok((f64::from_bits(peak), regular))
}

// 有限因子为零或绝对值至少为最小正规数的平方根时，两者相乘不会下溢。
// 用按位与合并判定，避免为常见的全通过输入逐项跳转。
fn regular_factors(values: &[f64]) -> bool {
    values
        .iter()
        .fold(true, |ok, &x| ok & regular_magnitude(x.abs().to_bits()))
}

fn checked_dot(pairs: impl Iterator<Item = (f64, f64)>, divisor: f64) -> Result<f64, Error> {
    let mut lost = false;
    let projection = compensated_sum(pairs.map(|(q, y)| {
        let term = q * (y / divisor);
        lost |= q != 0. && y != 0. && !term.is_normal();
        term
    }));
    if lost {
        Err(Error::NumericRange)
    } else {
        Ok(projection)
    }
}

fn reuse<T>(mut buffer: Vec<T>, size: usize) -> Result<Vec<T>, Error> {
    if buffer.capacity() < size {
        // 训练行数可能增加，先释放旧数组，避免同时保留两份 Q。
        drop(buffer);
        return reserve(size);
    }
    buffer.clear();
    Ok(buffer)
}

impl LeastSquares {
    /// 分解按行排列的设计矩阵。列数须为正，行数不能小于列数。
    /// 主元绝对值不超过首主元乘相对阈值时拒绝继续。阈值下限为机器精度乘较大维度。
    ///
    /// # Errors
    /// 形状、相对阈值或输入分量非法、归一化越界、数值秩不足或分配失败时返回错误。
    pub fn new(design: &[f64], columns: usize, relative_tolerance: f64) -> Result<Self, Error> {
        Self::factor(design, columns, relative_tolerance, None)
    }

    // 同一工作组的折按顺序训练。复用前一折的空间，每次完整重建分解。
    pub(crate) fn factor(
        design: &[f64],
        columns: usize,
        relative_tolerance: f64,
        previous: Option<Self>,
    ) -> Result<Self, Error> {
        if columns == 0 || !design.len().is_multiple_of(columns) || design.len() / columns < columns
        {
            return Err(Error::InvalidShape);
        }
        if !(relative_tolerance > 0. && relative_tolerance < 1.) {
            return Err(Error::InvalidTolerance);
        }
        let rows = design.len() / columns;
        let scale = peak_magnitude(design).map_err(|index| Error::NonFiniteDesign {
            row: index / columns,
            column: index % columns,
        })?;
        if scale == 0. {
            return Err(Error::RankDeficient { rank: 0 });
        }
        let (q, r, order) = previous
            .map(|model| (model.q, model.r, model.order))
            .unwrap_or_default();
        let mut q = reuse(q, design.len())?;
        // 首主元在按列归一化时选出，后续主元由上一次反射给出。
        let (mut pivot, mut largest) = (0, 0.);
        for j in 0..columns {
            let mut norm2 = 0.;
            for &value in design[j..].iter().step_by(columns) {
                let normalized = value / scale;
                if value != 0. && !normalized.is_normal() {
                    return Err(Error::NumericRange);
                }
                q.push(normalized);
                norm2 += normalized * normalized;
            }
            if norm2 > largest {
                (pivot, largest) = (j, norm2);
            }
        }
        let mut r = reuse(r, column_start(columns))?;
        let mut order = reuse(order, columns)?;
        order.extend(0..columns);
        let mut threshold = 0.;
        for k in 0..columns {
            let norm = largest.sqrt();
            if k == 0 {
                threshold = norm * relative_tolerance.max(f64::EPSILON * rows as f64);
            }
            if norm <= threshold {
                return Err(Error::RankDeficient { rank: k });
            }
            if pivot != k {
                order.swap(k, pivot);
                let (left, right) = q.split_at_mut(pivot * rows);
                left[k * rows..][..rows].swap_with_slice(&mut right[..rows]);
            }
            let (left, right) = q.split_at_mut((k + 1) * rows);
            let column = &mut left[k * rows..];
            let (upper, v) = column.split_at_mut(k);
            r.extend_from_slice(upper);
            // 反号选取对角元，构造反射向量时避免相近数相减。
            let diagonal = -norm.copysign(v[0]);
            r.push(diagonal);
            let first = v[0] - diagonal;
            v[0] /= diagonal;
            for x in &mut v[1..] {
                *x /= first;
            }
            (pivot, largest) = reflect_columns::<true>(v, right, rows);
        }
        // 逆序将反射作用在单位阵的前几列上，原地得到薄 Q。
        for k in (0..columns).rev() {
            let (left, right) = q.split_at_mut((k + 1) * rows);
            let (upper, v) = left[k * rows..].split_at_mut(k);
            reflect_columns::<false>(v, right, rows);
            upper.fill(0.);
            let tau = 1. - v[0];
            for x in &mut v[1..] {
                *x *= -tau;
            }
        }
        let regular_q = regular_factors(&q);
        Ok(Self {
            rows,
            regular_q,
            scale,
            q,
            r,
            order,
        })
    }

    /// 使设计矩阵与系数的乘积最接近给定响应（欧氏距离）。返回原始列序的系数。
    ///
    /// # Errors
    /// 响应长度与样本数不符、含非有限值、无法分配结果或计算越界时返回错误。
    pub fn solve(&self, response: &[f64]) -> Result<Vec<f64>, Error> {
        let mut out = Vec::new();
        self.solve_into(response, &mut out)?;
        Ok(out)
    }

    /// 与 [Self::solve] 相同，复用调用方的系数向量。容量足够时不分配。
    ///
    /// # Errors
    /// 错误与 [Self::solve] 相同。失败时清空系数，保留已有容量和分解。
    pub fn solve_into(&self, response: &[f64], out: &mut Vec<f64>) -> Result<(), Error> {
        out.clear();
        if response.len() != self.rows {
            return Err(Error::InvalidShape);
        }
        let (peak, regular_response) = magnitude_range::<true>(response)
            .map_err(|index| Error::NonFiniteResponse { index })?;
        let regular = self.regular_q && regular_response;
        let n = self.order.len();
        out.try_reserve_exact(n).map_err(|_| Error::Capacity)?;
        out.resize(n, 0.);
        if peak == 0. {
            return Ok(());
        }
        let result = self.solve_scaled(response, peak, regular, out);
        if result.is_err() {
            out.clear();
        }
        result
    }

    fn solve_scaled(
        &self,
        response: &[f64],
        peak: f64,
        regular: bool,
        out: &mut [f64],
    ) -> Result<(), Error> {
        // 很小的响应先放大。其余仅在中间结果越界时按响应峰值重试。
        let mut divisor = if peak < f64::MIN_POSITIVE.sqrt() {
            peak
        } else {
            1.
        };
        if let Err(error) = self.backsolve(response, divisor, regular, out) {
            if peak == divisor {
                return Err(error);
            }
            divisor = peak;
            self.backsolve(response, divisor, false, out)?;
        }
        let ratio = divisor / self.scale;
        for x in out {
            // 比值本身可能越界，而较小或较大的系数仍可使结果落在可表示范围。
            *x = if ratio.is_normal() {
                *x * ratio
            } else if ratio.is_infinite() {
                (*x * divisor) / self.scale
            } else {
                (*x / self.scale) * divisor
            };
            if !x.is_finite() {
                return Err(Error::NumericRange);
            }
        }
        Ok(())
    }

    fn backsolve(
        &self,
        response: &[f64],
        divisor: f64,
        regular: bool,
        out: &mut [f64],
    ) -> Result<(), Error> {
        let n = self.order.len();
        // 投影直接按原列序存入系数缓冲区，回代时依次覆盖。
        let mut cols = self.q.chunks_exact(self.rows).zip(&self.order);
        // 短响应仍按列对投影，避免四列分组的固定开销。
        if regular && self.rows >= 128 {
            while cols.len() >= 4 {
                // 四列共读一次响应，列内仍按原行序独立补偿。
                let [Some((a, &i)), Some((b, &j)), Some((c, &k)), Some((d, &l))] =
                    std::array::from_fn(|_| cols.next())
                else {
                    unreachable!()
                };
                let mut sums: [CompensatedSum; 4] = Default::default();
                for (r, &y) in response.iter().enumerate() {
                    sums[0].add(a[r] * y);
                    sums[1].add(b[r] * y);
                    sums[2].add(c[r] * y);
                    sums[3].add(d[r] * y);
                }
                [out[i], out[j], out[k], out[l]] = sums.map(CompensatedSum::total);
            }
        }
        while let Some((a, &i)) = cols.next() {
            if regular && let Some((b, &j)) = cols.next() {
                (out[i], out[j]) = dot_pair(response, a, b);
            } else if regular {
                out[i] = compensated_sum(a.iter().zip(response).map(|(q, y)| q * y));
            } else {
                out[i] = checked_dot(a.iter().copied().zip(response.iter().copied()), divisor)?;
            }
        }
        for k in (0..n).rev() {
            let projection = out[self.order[k]];
            let known = checked_dot(
                (k + 1..n).map(|j| (self.r[column_start(j) + k], out[self.order[j]])),
                1.,
            )?;
            let x = (projection - known) / self.r[column_start(k) + k];
            if !x.is_finite() {
                return Err(Error::NumericRange);
            }
            out[self.order[k]] = x;
        }
        Ok(())
    }

    /// 按样本顺序返回帽子矩阵的对角元，不构造方形投影矩阵。
    pub fn leverages(&self) -> impl ExactSizeIterator<Item = f64> + '_ {
        // 同时累加相邻行，逐列连续读取 Q。nth 可跳过块首，按块号检查缓存。
        const BLOCK: usize = 16;
        fn block(q: &[f64], rows: usize, start: usize) -> [f64; BLOCK] {
            let mut sums = [0.; BLOCK];
            for column in q.chunks_exact(rows) {
                let values = &column[start..start + BLOCK];
                for r in 0..BLOCK {
                    sums[r] += values[r] * values[r];
                }
            }
            sums
        }
        let mut sums = [0.; BLOCK];
        let mut cached = None;
        (0..self.rows).map(move |i| {
            let start = i / BLOCK * BLOCK;
            if self.rows - start < BLOCK {
                return self.q[i..].iter().step_by(self.rows).map(|x| x * x).sum();
            }
            if cached != Some(start) {
                sums = block(&self.q, self.rows, start);
                cached = Some(start);
            }
            sums[i % BLOCK]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quadratic;

    // 无量纲、良态小矩阵，容许分解与回代积累约 1e-12 的绝对误差。
    fn close(actual: &[f64], expected: &[f64]) {
        assert_eq!(actual.len(), expected.len());
        for (a, b) in actual.iter().zip(expected) {
            assert!((a - b).abs() < 1e-12, "{a} vs {b}");
        }
    }

    #[test]
    fn magnitude_preserves_extremes_and_reports_first_invalid_entry() -> Result<(), Error> {
        let tiny = f64::from_bits(1);
        assert_eq!(peak_magnitude(&[-0., 0.]).map(f64::to_bits), Ok(0));
        assert_eq!(peak_magnitude(&[-tiny, 0.]), Ok(tiny));
        assert_eq!(peak_magnitude(&[1., -f64::MAX, tiny]), Ok(f64::MAX));
        let mut data = vec![0.; 2051];
        data[1023] = -f64::MAX;
        data[2048] = 1.;
        assert_eq!(peak_magnitude(&data), Ok(f64::MAX));
        data[2049] = f64::NEG_INFINITY;
        data[2050] = f64::NAN;
        assert_eq!(peak_magnitude(&data), Err(2049));
        let bad = [1., 0., 0., f64::NEG_INFINITY, -f64::NAN, f64::INFINITY];
        assert_eq!(
            LeastSquares::new(&bad, 2, 1e-12).err(),
            Some(Error::NonFiniteDesign { row: 1, column: 1 })
        );
        let fit = LeastSquares::new(&[1.; 6], 1, 1e-12)?;
        assert_eq!(fit.solve(&bad), Err(Error::NonFiniteResponse { index: 3 }));
        Ok(())
    }

    #[test]
    fn projection_range_keeps_zero_and_the_normal_product_threshold() {
        let limit = f64::MIN_POSITIVE.sqrt();
        for x in [
            0.,
            -0.,
            f64::from_bits(1),
            f64::MIN_POSITIVE,
            limit.next_down(),
            limit,
            limit.next_up(),
            f64::MAX,
        ] {
            let regular = x == 0. || x.abs() >= limit;
            let mut response = [1.; 1025];
            response[1024] = -x;
            assert_eq!(
                magnitude_range::<true>(&response),
                Ok((x.abs().max(1.), regular))
            );
            assert_eq!(regular_factors(&response), regular);
        }
    }

    #[test]
    fn pivot_uses_updated_tails_and_first_tied_column() -> Result<(), Error> {
        // 第二列的首项不计入下一次比较，末列胜出。交换后第三列在并列时靠前。
        let matrix = [
            [8., 4., 0., 0.],
            [0., 2., 0., 0.],
            [0., 0., 2., 0.],
            [0., 0., 0., 4.],
        ];
        let model = LeastSquares::new(matrix.as_flattened(), 4, 1e-12)?;
        assert_eq!(model.order, [0, 3, 2, 1]);
        close(&model.solve(&[16., 4., 6., 16.])?, &[1., 2., 3., 4.]);
        Ok(())
    }

    #[test]
    fn paired_dots_keep_independent_cancellation() {
        // 每列的大项在不同位置相消，低位必须分别保留。
        let a = [1e20, 3., -1e20, 1.];
        let b = [2., -1e20, 7., 1e20];
        assert_eq!(dot_pair(&[1.; 4], &a, &b), (4., 9.));
    }

    #[test]
    fn grouped_projection_preserves_pivots_and_remaining_columns() -> Result<(), Error> {
        for cols in [4, 5, 6, 7, 8] {
            let design: Vec<_> = (0..128 * cols)
                .map(|i| {
                    if i / cols == i % cols {
                        (1 + i % cols) as f64
                    } else {
                        0.
                    }
                })
                .collect();
            let mut model = LeastSquares::new(&design, cols, 1e-12)?;
            assert!(model.regular_q);
            assert_eq!(model.order[0], cols - 1);
            let response: [f64; 128] = std::array::from_fn(|i| i as f64 - 2.);
            let result = model.solve(&response)?;
            model.regular_q = false;
            assert_eq!(result, model.solve(&response)?);
        }
        Ok(())
    }

    #[test]
    fn paired_projection_matches_checked_path_with_odd_column_count() -> Result<(), Error> {
        let design = quadratic::design(&[-2., -1., 0., 1., 2.], 1)?;
        let mut model = LeastSquares::new(&design, 3, 1e-12)?;
        assert_eq!(model.order[0], 2);
        let y = [4., -3., 7., 1., 2.];
        let result = model.solve(&y)?;
        // 两条路径的每列运算顺序一致，比较时不需要容差。
        model.regular_q = false;
        assert_eq!(result, model.solve(&y)?);
        Ok(())
    }

    #[test]
    fn pivoted_fit_reuses_design_and_returns_original_order() -> Result<(), Error> {
        // 斜率列先被选中。噪声 [1, -2, 1] 与截距和斜率列都正交。
        let fit = LeastSquares::new(&[1., -2., 1., 0., 1., 2.], 2, 1e-12)?;
        close(&fit.solve(&[-2., 1., 10.])?, &[3., 3.]);
        close(
            &fit.leverages().collect::<Vec<_>>(),
            &[5. / 6., 1. / 3., 5. / 6.],
        );
        assert_eq!(fit.solve(&[1.]), Err(Error::InvalidShape));
        assert_eq!(
            fit.solve(&[1., f64::NAN, 3.]),
            Err(Error::NonFiniteResponse { index: 1 })
        );
        close(&fit.solve(&[6., 4., 2.])?, &[4., -1.]);
        assert_eq!(fit.solve(&[0.; 3])?, [0.; 2]);
        Ok(())
    }

    #[test]
    fn leverages_keep_row_order_across_blocks_skips_and_tail() -> Result<(), Error> {
        // 无量纲网格。按列累加顺序不变，每行结果应逐位一致。
        let factors: Vec<_> = (0..51)
            .flat_map(|i| [(i % 7) as f64, (i / 7) as f64])
            .collect();
        let fit = LeastSquares::new(&quadratic::design(&factors, 2)?, 6, 1e-12)?;
        let expected: Vec<_> = (0..51)
            .map(|i| {
                fit.q
                    .chunks_exact(fit.rows)
                    .map(|col| col[i] * col[i])
                    .sum::<f64>()
                    .to_bits()
            })
            .collect();
        assert!(
            fit.leverages()
                .map(f64::to_bits)
                .eq(expected.iter().copied())
        );
        let mut iter = fit.leverages();
        assert_eq!(iter.nth(7).map(f64::to_bits), Some(expected[7]));
        assert_eq!(iter.nth(34).map(f64::to_bits), Some(expected[42]));
        assert_eq!(iter.len(), 8);
        assert!(iter.map(f64::to_bits).eq(expected[43..].iter().copied()));
        Ok(())
    }

    #[test]
    fn quadratic_response_recovers_interaction_and_leverage_trace() -> Result<(), Error> {
        let mut factors = Vec::new();
        let mut values = Vec::new();
        for x in [-1., 0., 1.] {
            for y in [-1., 0., 1.] {
                factors.extend([x, y]);
                values.push(2. + 3. * x - y + 4. * x * x - 2. * y * y + 5. * x * y);
            }
        }
        let design = quadratic::design(&factors, 2)?;
        let fit = LeastSquares::new(&design, 6, 1e-12)?;
        let beta = fit.solve(&values)?;
        close(&beta, &[2., 3., -1., 4., -2., 5.]);
        close(&[quadratic::evaluate(&[0.5, -0.5], &beta)?], &[3.25]);
        close(&[fit.leverages().sum()], &[6.]);
        Ok(())
    }

    #[test]
    fn ranks_and_dimensions_are_checked_before_solving() {
        for (data, n) in [
            (&[][..], 1),
            (&[1.][..], 0),
            (&[1., 2.][..], 2),
            (&[1.; 5][..], 2),
        ] {
            assert_eq!(
                LeastSquares::new(data, n, 1e-12).err(),
                Some(Error::InvalidShape)
            );
        }
        for tol in [0., 1., -1., f64::NAN] {
            assert_eq!(
                LeastSquares::new(&[1.], 1, tol).err(),
                Some(Error::InvalidTolerance)
            );
        }
        assert_eq!(
            LeastSquares::new(&[1., 2., f64::INFINITY, 4.], 2, 1e-12).err(),
            Some(Error::NonFiniteDesign { row: 1, column: 0 })
        );
        assert_eq!(
            LeastSquares::new(&[0.; 6], 2, 1e-12).err(),
            Some(Error::RankDeficient { rank: 0 })
        );
        for delta in [0., 1e-14] {
            assert_eq!(
                LeastSquares::new(&[1., 1., 0., delta], 2, 1e-12).err(),
                Some(Error::RankDeficient { rank: 1 })
            );
        }
        assert!(LeastSquares::new(&[1., 1., 0., 1e-8], 2, 1e-12).is_ok());
    }

    #[test]
    fn small_leading_component_survives_reflection() -> Result<(), Error> {
        let fit = LeastSquares::new(&[1e-20, 1.], 1, 1e-12)?;
        close(&fit.solve(&[1e20, 0.])?, &[1.]);
        // 首行杠杆值为 1e-40 / (1 + 1e-40)，按相对误差比较。
        let first = fit.leverages().next().ok_or(Error::InvalidShape)?;
        assert!((first / 1e-40 - 1.).abs() < 1e-12);
        Ok(())
    }

    #[test]
    fn large_orthogonal_response_does_not_erase_the_fit() -> Result<(), Error> {
        let subnormal = f64::from_bits(1);
        let mixed = LeastSquares::new(&[0., subnormal, subnormal], 1, 1e-12)?;
        assert_eq!(mixed.solve(&[1., subnormal, 0.]), Err(Error::NumericRange));
        let sparse = LeastSquares::new(&[0., 1e-200, 1e-100], 1, 1e-12)?;
        close(&sparse.solve(&[1e300, 1., 0.])?, &[1.]);
        let large = LeastSquares::new(&[f64::MAX; 2], 1, 1e-12)?;
        close(&large.solve(&[f64::MAX; 2])?, &[1.]);
        let fit = LeastSquares::new(&[0., 1e-100], 1, 1e-12)?;
        close(&fit.solve(&[1e300, 1e-100])?, &[1.]);
        assert_eq!(
            LeastSquares::new(&[1e300, 1e-100], 1, 1e-12).err(),
            Some(Error::NumericRange)
        );
        Ok(())
    }

    #[test]
    fn backsolve_rescales_before_losing_a_small_coefficient() -> Result<(), Error> {
        let model = LeastSquares::new(&[1e-100, 1e-300, 0., 1e-100], 2, 1e-12)?;
        let beta = model.solve(&[0., 1e-140])?;
        // 回代乘积约 1e-340，先缩放响应再还原两个可表示的系数。
        close(&[beta[0] / 1e-240, beta[1] / 1e-40], &[-1., 1.]);
        Ok(())
    }

    #[test]
    fn projection_checks_both_factors_at_the_normal_boundary() -> Result<(), Error> {
        let limit = f64::MIN_POSITIVE.sqrt();
        let fit = LeastSquares::new(&[limit, 1.], 1, 1e-12)?;
        // 首个乘积恰好等于最小正规数。第二行的响应设为 0。
        assert_eq!(fit.solve(&[limit, 0.])?, [f64::MIN_POSITIVE]);
        let smaller = LeastSquares::new(&[limit / 2., 1.], 1, 1e-12)?;
        assert_eq!(smaller.solve(&[limit, 0.])?, [f64::MIN_POSITIVE / 2.]);
        let mut out = vec![2.];
        assert_eq!(
            fit.solve_into(&[1., f64::NAN], &mut out),
            Err(Error::NonFiniteResponse { index: 1 })
        );
        assert!(out.is_empty());
        Ok(())
    }

    #[test]
    fn coefficient_storage_survives_retries() -> Result<(), Error> {
        let model = LeastSquares::new(&[1e-310], 1, 1e-12)?;
        let mut out = vec![0.; 4];
        let address = out.as_ptr();
        model.solve_into(&[2e-310], &mut out)?;
        close(&out, &[2.]);
        assert_eq!(model.solve_into(&[1.], &mut out), Err(Error::NumericRange));
        assert!(out.is_empty());
        model.solve_into(&[0.], &mut out)?;
        assert_eq!(out, [0.]);
        assert_eq!(model.solve_into(&[], &mut out), Err(Error::InvalidShape));
        assert!(out.is_empty());
        model.solve_into(&[1e-310], &mut out)?;
        close(&out, &[1.]);
        assert_eq!(address, out.as_ptr());
        Ok(())
    }

    #[test]
    fn common_units_do_not_change_coefficients() -> Result<(), Error> {
        for scale in [1e-300, 1e-150, 1., 1e150, 1e300] {
            let design = [1., 0., 0., 1., 1., 1.].map(|v| v * scale);
            let fit = LeastSquares::new(&design, 2, 1e-12)?;
            close(&fit.solve(&[scale, 2. * scale, 3. * scale])?, &[1., 2.]);
        }
        let tiny = LeastSquares::new(&[1e-310], 1, 1e-12)?;
        assert_eq!(tiny.solve(&[1.]), Err(Error::NumericRange));
        Ok(())
    }
}
