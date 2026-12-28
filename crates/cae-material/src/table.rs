//! 一维物性表的分段线性插值和有向积分。

use crate::MaterialError;

/// 借用两列数据的物性表。坐标在表外时沿用最近端点的值。
#[derive(Clone, Copy)]
pub struct PropertyTable<'a> {
    knots: &'a [f64],
    values: &'a [f64],
    // 近似等距表缓存平均步长倒数，零表示未缓存步长。
    inverse_step: f64,
    // 首个区间符合平均步长时优先检查直接命中。只影响选路，不假定后续等距。
    direct: bool,
}

#[cold]
fn check_knots(knots: &[f64], start: usize) -> Result<(), MaterialError> {
    if let Some(i) = knots
        .windows(2)
        .position(|w| !w[1].is_finite() || w[1] <= w[0])
    {
        return Err(MaterialError::InvalidKnot {
            index: start + i + 1,
        });
    }
    Ok(())
}

impl<'a> PropertyTable<'a> {
    /// 坐标和值须等长且非空。常量表只需一个值，坐标可以省略。
    ///
    /// # Errors
    /// 列长度不符、坐标未严格递增或任意元素非有限时返回错误。
    pub fn new(knots: &'a [f64], values: &'a [f64]) -> Result<Self, MaterialError> {
        Self::build::<true>(knots, values)
    }

    /// 完整校验两列并查询一次，省去等距估算。重复查询请复用 [Self::new] 构造的表。
    /// 命中节点时返回原值，超出范围时返回最近端点值。
    ///
    /// # Errors
    /// 与先调用 [Self::new] 再调用 [Self::value] 相同，表错误优先于非有限查询坐标。
    #[inline(always)]
    pub fn value_once(knots: &'a [f64], values: &'a [f64], x: f64) -> Result<f64, MaterialError> {
        // 短表分开归约校验和计数，便于独立向量化。
        // 校验失败时复用常规路径，保留列与下标的报错次序。
        if let [value] = values
            && knots.len() <= 1
            && knots.first().is_none_or(|k| k.is_finite())
            && value.is_finite()
            && x.is_finite()
        {
            return Ok(*value);
        }
        if (2..=48).contains(&knots.len()) && knots.len() == values.len() {
            let last = knots.len() - 1;
            let valid = knots[0].is_finite()
                & knots[last].is_finite()
                & values[last].is_finite()
                & x.is_finite();
            #[inline(always)]
            fn scan(knots: &[f64], values: &[f64], x: f64) -> (bool, usize) {
                let mut valid = true;
                let right = knots.iter().filter(|&&k| k < x).count();
                for (pair, value) in knots.windows(2).zip(values) {
                    valid &= (pair[0] < pair[1]) & (value.abs() <= f64::MAX);
                }
                (valid, right)
            }
            // 固定短切片长度，避免动态循环的向量尾部处理。
            macro_rules! scan_short {
                ($($n:literal),*) => {
                    match knots.len() {
                        $($n => scan(&knots[..$n], &values[..$n], x),)*
                        _ => scan(knots, values, x),
                    }
                };
            }
            let (ordered, right) = scan_short!(2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16);
            if valid & ordered {
                return Ok(Self {
                    knots,
                    values,
                    inverse_step: 0.,
                    direct: false,
                }
                .sample(x, right));
            }
        }
        Self::checked_value(knots, values, x)
    }

    // 长表与短表的错误定位共用完整校验，避免将分块扫描内联到每个调用点。
    fn checked_value(knots: &'a [f64], values: &'a [f64], x: f64) -> Result<f64, MaterialError> {
        Self::build::<false>(knots, values)?.value(x)
    }

    /// 直接查询已经校验过的有序数据，表外沿用最近端点值。
    ///
    /// 调用方须保证坐标严格递增且两列元素均有限。此方法不扫描两列，
    /// 违反前提时结果无意义。输入未经校验时请使用 [Self::value_once]。
    /// 单值表允许省略坐标。时间复杂度为 O(log n)，不分配内存。
    ///
    /// # Errors
    /// 先报告列长度错误，再报告非有限查询坐标。
    #[inline(always)]
    pub fn value_sorted(knots: &'a [f64], values: &'a [f64], x: f64) -> Result<f64, MaterialError> {
        Self::check_shape(knots, values)?;
        if !x.is_finite() {
            return Err(MaterialError::InvalidInput("x"));
        }
        let table = Self {
            knots,
            values,
            inverse_step: 0.,
            direct: false,
        };
        Ok(table.finite_value(x))
    }

    #[inline(always)]
    fn finite_value(&self, x: f64) -> f64 {
        if self.knots.len() <= 1 {
            return self.values[0];
        }
        let last = self.knots.len() - 1;
        // 同时比较两端，延拓时只选择一次下标，保留端点原值的符号位。
        let low = x <= self.knots[0];
        if low | (x >= self.knots[last]) {
            return self.values[if low { 0 } else { last }];
        }

        // 至多 17 个内部节点时，一次选窗即可计数。
        let right = if last <= 18 {
            Self::sorted_right(self.knots, x)
        } else {
            self.locate(x)
        };
        self.sample_interior(x, right)
    }

    // 表内查询统一返回首个不小于 x 的节点下标，估算与计数共用一次插值。
    #[inline(always)]
    fn sorted_right(knots: &[f64], x: f64) -> usize {
        let last = knots.len() - 1;
        // 长表先看中间节点是否在跨度中点附近（八个平均步长内），
        // 避免为明显不等距的表做除法和额外的随机访问。
        if last >= 128 {
            let span = knots[last] - knots[0];
            let offset = knots[last / 2] - knots[0] - span * 0.5;
            if offset.abs() * last as f64 <= span * 8. {
                // 估算可能舍入、溢出或偏离实际分布，必须用原坐标核对。
                let i = (((x - knots[0]) * (last as f64 / span)) as usize).min(last - 1);
                if (knots[i] <= x) & (x <= knots[i + 1]) {
                    // 命中左节点时让插值函数直接返回该节点原值，保留符号位。
                    if x == knots[i] {
                        return i;
                    }
                    return i + 1;
                }
                // 估算位置略有偏差时，先用原坐标框住查询点，再计数内部节点。
                let center = i.clamp(8, last - 8);
                if (knots[center - 8] < x) & (x <= knots[center + 8]) {
                    return center - 7
                        + knots[center - 7..center + 8]
                            .iter()
                            .filter(|&&k| k < x)
                            .count();
                }
            }
        }
        1 + Self::count_smaller(&knots[1..last], x)
    }

    #[inline(always)]
    fn count_smaller(knots: &[f64], x: f64) -> usize {
        // 首尾两窗之间至多漏掉一个节点。用首窗后的节点选窗，
        // 目标若在窗口右侧，计数自然指向紧随其后的节点。
        fn window<const W: usize>(knots: &[f64], x: f64) -> usize {
            let start = if knots[W] < x { knots.len() - W } else { 0 };
            start + knots[start..start + W].iter().filter(|&&k| k < x).count()
        }
        // 短表按固定偶数宽度计数，便于向量化。奇数长度单独比较尾项。
        #[inline(always)]
        fn count<const N: usize>(knots: &[f64], x: f64) -> usize {
            let even = N - N % 2;
            let n = knots[..even].iter().filter(|&&k| k < x).count();
            n + usize::from(N != even && knots[even] < x)
        }
        match knots.len() {
            0 => 0,
            1 => usize::from(knots[0] < x),
            2 => count::<2>(knots, x),
            3 => count::<3>(knots, x),
            4 => count::<4>(knots, x),
            5 => count::<5>(knots, x),
            6 => count::<6>(knots, x),
            7 => count::<7>(knots, x),
            8 => count::<8>(knots, x),
            9 => count::<9>(knots, x),
            10 => count::<10>(knots, x),
            11..=17 => window::<8>(knots, x),
            18..=33 => window::<16>(knots, x),
            _ => Self::binary_right(knots, x),
        }
    }

    // 长表二分至多剩 16 项后，统一计数，省去末尾几次依赖上次结果的访存。
    // 严格小于 x 的节点数始终在闭区间 [start, start + len] 内。
    #[inline]
    fn binary_right(knots: &[f64], x: f64) -> usize {
        let mut start = 0;
        let mut len = knots.len();
        while len > 16 {
            let half = len / 2;
            if knots[start + half - 1] < x {
                start += half;
            }
            len -= half;
        }
        // 靠近末端时把窗口左移，补进来的节点都严格小于 x。
        let start = start.min(knots.len() - 16);
        start + knots[start..start + 16].iter().filter(|&&k| k < x).count()
    }

    fn check_shape(knots: &[f64], values: &[f64]) -> Result<(), MaterialError> {
        // 先处理省略坐标的常量表，让后续索引可以直接利用两列等长的条件。
        if knots.is_empty() && values.len() == 1 {
            return Ok(());
        }
        if knots.len() != values.len() || knots.is_empty() {
            return Err(MaterialError::TableLength {
                knots: knots.len(),
                values: values.len(),
            });
        }
        Ok(())
    }

    fn build<const PREPARE: bool>(
        knots: &'a [f64],
        values: &'a [f64],
    ) -> Result<Self, MaterialError> {
        Self::check_shape(knots, values)?;
        let mut inverse_step = 0.;
        if knots.first().is_some_and(|x| !x.is_finite()) {
            return Err(MaterialError::InvalidKnot { index: 0 });
        }
        if knots.len() >= 2 {
            let last = knots.len() - 1;
            let inv = if PREPARE {
                last as f64 / (knots[last] - knots[0])
            } else {
                0.
            };
            // 定位会核对相邻区间，允许节点偏离理想位置至多一个平均步长。
            let mut regular = inv.is_normal();
            // 一旦某块偏移超限，后续块只检查坐标合法性。短块限制额外的位置估算。
            const KNOT_BLOCK: usize = 128;
            if knots.len() == 2 {
                if !knots[1].is_finite() || knots[1] <= knots[0] {
                    return Err(MaterialError::InvalidKnot { index: 1 });
                }
            } else if knots.len() <= KNOT_BLOCK {
                let mut valid = knots[last].is_finite();
                for (i, w) in knots.windows(2).enumerate() {
                    valid &= w[1] > w[0];
                    if PREPARE {
                        regular &= ((w[0] - knots[0]) * inv - f64::from(i as u32)).abs() <= 1.;
                    }
                }
                if !valid {
                    check_knots(knots, 0)?;
                }
            } else {
                for (block, chunk) in knots[1..].chunks(KNOT_BLOCK).enumerate() {
                    let start = block * KNOT_BLOCK;
                    let pairs = knots[start..=start + chunk.len()].windows(2);
                    // 上一块末端已验证。只需确认这一块严格递增且末端有限。
                    let mut valid = knots[start + chunk.len()].is_finite();
                    // 长表分开归约，便于向量化。块内下标小于 KNOT_BLOCK。
                    valid &= pairs.clone().fold(true, |ok, w| ok & (w[1] > w[0]));
                    if regular {
                        let base = start as f64;
                        regular = pairs.enumerate().fold(true, |ok, (i, w)| {
                            ok & (((w[0] - knots[0]) * inv - (base + f64::from(i as u32))).abs()
                                <= 1.)
                        });
                    }
                    if !valid {
                        check_knots(&knots[start..=start + chunk.len()], start)?;
                    }
                }
            }
            if regular {
                inverse_step = inv;
            }
        }
        if let Some(index) = first_non_finite(values) {
            return Err(MaterialError::InvalidValue { index });
        }
        Ok(Self {
            knots,
            values,
            inverse_step,
            direct: inverse_step != 0.
                && ((knots[1] - knots[0]) * inverse_step - 1.).abs() <= f64::EPSILON,
        })
    }

    // 只在表内调用。倒数乘法可能舍入到邻区间，跨度也可能溢出。
    // 同时比较估算区间两端，得到该区间或邻区间的右端下标。
    // 用原坐标核对，未命中时与未缓存步长的表共用内部节点计数。
    #[inline(always)]
    fn locate(&self, x: f64) -> usize {
        if x <= self.knots[0] {
            return 0;
        }
        if self.inverse_step != 0. {
            let i = (((x - self.knots[0]) * self.inverse_step) as usize).min(self.knots.len() - 2);
            let right = i + usize::from(self.knots[i] < x) + usize::from(self.knots[i + 1] < x);
            if right > 0
                && right < self.knots.len()
                && (self.knots[right - 1] < x) & (x <= self.knots[right])
            {
                return right;
            }
        }
        Self::sorted_right(self.knots, x)
    }

    /// 定位插值区间，命中表中坐标时直接返回原值。
    ///
    /// # Errors
    /// 查询坐标非有限时返回错误。
    #[inline]
    pub fn value(&self, x: f64) -> Result<f64, MaterialError> {
        if !x.is_finite() {
            return Err(MaterialError::InvalidInput("x"));
        }
        if self.direct {
            return Ok(self.direct_value(x));
        }
        Ok(self.finite_value(x))
    }

    /// 按输入顺序批量查询并写入等长输出，不分配堆内存。坐标可无序或重复。
    /// 每个结果等同于单独调用 [Self::value]。允许空批次。
    ///
    /// # Errors
    /// 先检查输出长度，再报告首个非有限查询坐标。失败时不修改输出。
    #[inline]
    pub fn values_into(&self, queries: &[f64], output: &mut [f64]) -> Result<(), MaterialError> {
        if queries.len() != output.len() {
            return Err(MaterialError::QueryLength {
                queries: queries.len(),
                output: output.len(),
            });
        }
        if let Some(index) = first_non_finite(queries) {
            return Err(MaterialError::InvalidQuery { index });
        }
        if self.values.len() == 1 {
            output.fill(self.values[0]);
        } else if self.inverse_step != 0. {
            if self.direct {
                for (&x, y) in queries.iter().zip(output) {
                    *y = self.direct_value(x);
                }
                return Ok(());
            }
            // 展开常见定位路径，给独立查询留出交错执行的机会。
            let (xs, tail) = queries.as_chunks::<4>();
            let (ys, rest) = output.as_chunks_mut::<4>();
            for (x, y) in xs.iter().zip(ys) {
                for j in 0..4 {
                    y[j] = self.finite_value(x[j]);
                }
            }
            for (&x, y) in tail.iter().zip(rest) {
                *y = self.finite_value(x);
            }
        } else {
            // 每块先尝试沿用附近的区间，第二次远跳时改用交错二分。
            const BLOCK: usize = 128;
            for (xs, ys) in queries.chunks(BLOCK).zip(output.chunks_mut(BLOCK)) {
                self.irregular_batch(xs, ys);
            }
        }
        Ok(())
    }

    // 优先核对估算区间，精确命中返回节点原值，表外或估算偏移时复用常规定位。
    #[inline(always)]
    fn direct_value(&self, x: f64) -> f64 {
        let last = self.knots.len() - 1;
        let i = (((x - self.knots[0]) * self.inverse_step) as usize).min(last - 1);
        if (self.knots[i] < x) & (x <= self.knots[i + 1]) {
            self.sample_interior(x, i + 1)
        } else if x == self.knots[i] {
            self.values[i]
        } else {
            self.finite_value(x)
        }
    }

    fn irregular_batch(&self, queries: &[f64], output: &mut [f64]) {
        let last = self.knots.len() - 1;
        let mut right = 1;
        let mut missed = false;
        for (i, &x) in queries.iter().enumerate() {
            if x <= self.knots[0] {
                output[i] = self.values[0];
                continue;
            }
            if x >= self.knots[last] {
                output[i] = self.values[last];
                continue;
            }
            // 表内坐标严格大于首节点且小于末节点，只有存在相邻区间时才访问它。
            let nearby = if x > self.knots[right] {
                (x <= self.knots[right + 1]).then_some(right + 1)
            } else if x <= self.knots[right - 1] {
                (x > self.knots[right - 2]).then_some(right - 1)
            } else {
                Some(right)
            };
            if let Some(next) = nearby {
                right = next;
            } else {
                if missed {
                    self.binary_batch(&queries[i..], &mut output[i..]);
                    return;
                }
                missed = true;
                right = self.knots.partition_point(|&k| k < x);
            }
            output[i] = self.sample(x, right);
        }
    }

    fn binary_batch(&self, queries: &[f64], output: &mut [f64]) {
        let (xs, tail) = queries.as_chunks::<8>();
        let (ys, rest) = output.as_chunks_mut::<8>();
        for (x, y) in xs.iter().zip(ys) {
            // 远跳后若进入表外常量段，直接沿用单点的端点判断。
            if x[0] <= self.knots[0] || x[0] >= self.knots[self.knots.len() - 1] {
                for (&query, value) in x.iter().zip(y) {
                    *value = self.finite_value(query);
                }
                continue;
            }
            let mut base = [0; 8];
            // 首个不小于查询值的下标在 [base, base + size) 内，包含表外的 n。
            // 八次二分共用步长，奇数长度时左侧保留一个额外候选。
            let mut size = self.knots.len() + 1;
            while size > 1 {
                let half = size / 2;
                for j in 0..8 {
                    let mid = base[j] + half;
                    if self.knots[mid - 1] < x[j] {
                        base[j] = mid;
                    }
                }
                size -= half;
            }
            for j in 0..8 {
                y[j] = self.sample(x[j], base[j]);
            }
        }
        for (&x, y) in tail.iter().zip(rest) {
            *y = self.finite_value(x);
        }
    }

    /// 按表内分段求梯形面积，表外按常量积分。交换上下限会改变符号。
    /// 结果单位是坐标单位与物性单位的乘积。
    ///
    /// # Errors
    /// 上下限非有限或分段面积、累积结果超出有限范围时返回错误。
    #[inline]
    pub fn integral(&self, from: f64, to: f64) -> Result<f64, MaterialError> {
        if !from.is_finite() {
            return Err(MaterialError::InvalidInput("from"));
        }
        if !to.is_finite() {
            return Err(MaterialError::InvalidInput("to"));
        }
        if from == to {
            return Ok(0.);
        }
        if self.values.len() == 1 {
            // 单点表的坐标不应改变常量积分的舍入与越界行为。
            let width = to - from;
            let value = self.values[0];
            let area = if width.is_finite() {
                width * value
            } else {
                (to * 0.5 - from * 0.5) * (value * 2.)
            };
            return if area.is_finite() {
                Ok(area)
            } else {
                Err(MaterialError::NumericRange)
            };
        }
        self.integrate_segments(from, to)
    }

    fn integrate_segments(&self, from: f64, to: f64) -> Result<f64, MaterialError> {
        let (low, high) = (from.min(to), from.max(to));
        let last = self.knots.len() - 1;
        let start = if low <= self.knots[0] {
            0
        } else if low > self.knots[last] {
            last + 1
        } else {
            self.locate(low)
        };
        // 两端落在同一区间时，直接复用左端的定位结果。
        let end = if high > self.knots[last] {
            last + 1
        } else if high <= self.knots[start] {
            start
        } else {
            self.locate(high)
        };
        let mut left = (low, self.sample(low, start));
        let first = start + usize::from(self.knots.get(start) == Some(&low));
        let inner = self.knots[first..end]
            .iter()
            .copied()
            .zip(self.values[first..end].iter().copied());
        let mut sum = 0_f64;
        let mut correction = 0.;
        for right in inner.chain(std::iter::once((high, self.sample(high, end)))) {
            let width = right.0 - left.0;
            let height = left.1 + right.1;
            let area = if !width.is_finite() {
                // 跨越零点的区间宽度可能溢出，改用半宽乘以两端值之和。
                (right.0 * 0.5 - left.0 * 0.5) * height
            } else if !height.is_finite() || width < 2. * f64::MIN_POSITIVE {
                // 两端值的和可能溢出，极小的区间宽度也不宜提前减半。
                width * left.1.midpoint(right.1)
            } else {
                // 两个相邻梯形可能相消。先保留端点相加的低位，避免
                // 小节点值在计算两个梯形面积时都被舍去。
                let half = width * 0.5;
                correction += half * roundoff(left.1, right.1, height);
                half * height
            };
            // 补偿求和保留大幅正负变化之间的小区间贡献。
            let next = sum + area;
            correction += roundoff(sum, area, next);
            sum = next;
            left = right;
        }
        let result = sum + correction;
        if !result.is_finite() {
            return Err(MaterialError::NumericRange);
        }
        Ok(if from < to { result } else { -result })
    }

    // right 是首个不小于 x 的坐标下标，查询和积分共用定位结果。
    #[inline]
    fn sample(&self, x: f64, right: usize) -> f64 {
        if right == 0 {
            return self.values[0];
        }
        if right == self.knots.len() {
            return self.values[right - 1];
        }
        self.sample_interior(x, right)
    }

    // 调用方保证 1 <= right < self.knots.len()，且 right 是首个不小于 x 的节点下标。
    #[inline(always)]
    fn sample_interior(&self, x: f64, right: usize) -> f64 {
        let (lo, hi) = (self.knots[right - 1], self.knots[right]);
        if hi == x {
            return self.values[right];
        }
        let (a, b) = (self.values[right - 1], self.values[right]);
        let width = hi - lo;
        let left_distance = x - lo;
        let right_distance = hi - x;
        // 对跨零的区间，先检查两端距离是否都已舍入到相同数值。
        if lo < 0. && hi > 0. && left_distance == right_distance {
            let slope = (b * 0.5 - a * 0.5) / (hi * 0.5 - lo * 0.5);
            if slope.is_normal() {
                return slope.mul_add(x - lo.midpoint(hi), a.midpoint(b));
            }
        }
        // 选择更近的端点，避免接近右端时左侧权重提前舍入为零。
        let (start, end, offset) = if left_distance <= right_distance {
            (a, b, left_distance)
        } else {
            (b, a, right_distance)
        };
        // 跨度溢出时，权重只能是零或 NaN，也会进入缩放路径。
        let t = offset / width;
        let delta = end - start;
        if delta.abs() <= f64::MAX && t >= f64::MIN_POSITIVE {
            return delta.mul_add(t, start);
        }
        Self::scaled_sample(lo, hi, start, end, offset)
    }

    #[cold]
    fn scaled_sample(lo: f64, hi: f64, start: f64, end: f64, offset: f64) -> f64 {
        let width = hi - lo;
        let (offset, span) = if width.is_finite() {
            (offset, width)
        } else {
            (offset * 0.5, hi * 0.5 - lo * 0.5)
        };
        let t = offset / span;
        let delta = end - start;
        if !delta.is_finite() {
            // 两端异号且差值溢出时，凸组合的两项都不超过各自端点。
            start * (1. - t) + end * t
        } else if t < f64::MIN_POSITIVE && offset <= 1. {
            // 极小的插值权重可能下溢，而它乘以物性差后仍可表示。
            if span < 1. && delta.abs() < 1. {
                (delta / span).mul_add(offset, start)
            } else {
                start + (offset * delta) / span
            }
        } else {
            delta.mul_add(t, start)
        }
    }
}

// 按块归约有限性，限制列起始位置出错时的额外扫描。
#[inline]
fn first_non_finite(values: &[f64]) -> Option<usize> {
    // 短切片直接查首错，省去分块和失败后的二次定位。
    if values.len() <= 16 {
        return values.iter().position(|x| !x.is_finite());
    }
    const BLOCK: usize = 1024;
    for (block, chunk) in values.chunks(BLOCK).enumerate() {
        if !chunk.iter().fold(true, |ok, x| ok & x.is_finite())
            && let Some(i) = chunk.iter().position(|x| !x.is_finite())
        {
            return Some(block * BLOCK + i);
        }
    }
    None
}

// 已知 sum = a + b，先减去绝对值较大的项以恢复低位。
fn roundoff(a: f64, b: f64, sum: f64) -> f64 {
    if a.abs() >= b.abs() {
        (a - sum) + b
    } else {
        (b - sum) + a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_counts_only_smaller_knots() -> Result<(), MaterialError> {
        for n in (2..=68).chain([128, 129, 130, 257, 1025]) {
            let mut xs: Vec<_> = (0..n).map(|i| f64::from(i * i)).collect();
            let mut ys: Vec<_> = xs.iter().map(|x| -x).collect();
            ys[n as usize / 2] = -0.;
            let table = PropertyTable::new(&xs, &ys)?;
            // 长表覆盖首尾和内部区间，避免对每个节点都重复校验整表。
            for &k in xs.iter().step_by(if n > 130 { 16 } else { 1 }) {
                for q in [k.next_down(), k, k.next_up()] {
                    // 用原始节点的二分结果独立核对两种单点入口。
                    let right = xs.partition_point(|&k| k < q);
                    let expected = table.sample(q, right).to_bits();
                    assert_eq!(table.value(q)?.to_bits(), expected);
                    assert_eq!(
                        PropertyTable::value_sorted(&xs, &ys, q)?.to_bits(),
                        expected
                    );
                    // 长表单查每次都要重新校验两列，只在中点重复检查该入口。
                    if n <= 130 || k == xs[xs.len() / 2] {
                        assert_eq!(PropertyTable::value_once(&xs, &ys, q)?.to_bits(), expected);
                    }
                }
            }
            ys[0] = f64::INFINITY;
            let last = xs.len() - 1;
            xs[last] = xs[last - 1];
            assert_eq!(
                PropertyTable::value_once(&xs, &ys, f64::NAN),
                Err(MaterialError::InvalidKnot { index: last })
            );
        }
        Ok(())
    }

    #[test]
    fn short_query_validates_beyond_clamped_endpoint() {
        let knots = [0., 1., 2., 3.];
        let values = [1., 2., 3., 4.];
        for (xs, ys, error) in [
            (
                knots,
                [1., 2., 3., f64::NAN],
                MaterialError::InvalidValue { index: 3 },
            ),
            (
                [0., 1., 1., 3.],
                values,
                MaterialError::InvalidKnot { index: 2 },
            ),
            (
                [0., 1., 2., f64::INFINITY],
                values,
                MaterialError::InvalidKnot { index: 3 },
            ),
        ] {
            assert_eq!(PropertyTable::value_once(&xs, &ys, -1.), Err(error));
        }
    }

    #[test]
    fn clamping_checks_every_short_table_value() {
        for n in 2..=17 {
            let knots: Vec<_> = (0..n).map(f64::from).collect();
            let mut values = knots.clone();
            for index in 0..values.len() {
                values[index] = f64::NAN;
                for x in [-1., 20.] {
                    assert_eq!(
                        PropertyTable::value_once(&knots, &values, x),
                        Err(MaterialError::InvalidValue { index })
                    );
                }
                values[index] = knots[index];
            }
        }
    }

    #[test]
    fn single_query_matches_prepared_bits() -> Result<(), MaterialError> {
        let knots: Vec<_> = (0..259).map(|i| f64::from(i * i)).collect();
        let values: Vec<_> = knots.iter().map(|x| -x - 1.).collect();
        for (xs, ys) in [
            (&[][..], &[-0.][..]),
            (&[2.], &[7.]),
            (&[-f64::MAX, f64::MAX], &[f64::MAX, -f64::MAX]),
            (&[-1., 0., 1., 2.], &[2., -0., 9., -7.]),
            (&knots, &values),
        ] {
            let table = PropertyTable::new(xs, ys)?;
            for x in [-2., 0., 0.5, 1., 1.75, 16384., 40000.25, f64::MAX] {
                assert_eq!(
                    PropertyTable::value_sorted(xs, ys, x)?.to_bits(),
                    table.value(x)?.to_bits()
                );
                assert_eq!(
                    PropertyTable::value_once(xs, ys, x)?.to_bits(),
                    table.value(x)?.to_bits()
                );
            }
        }
        Ok(())
    }

    #[test]
    fn short_regular_tables_keep_endpoint_bits_on_estimate_misses() -> Result<(), MaterialError> {
        // 等距起始，倒数估算落在相邻区间。对照原坐标二分，覆盖计数和选窗的交界。
        for n in [7, 10, 12, 13, 19, 20] {
            let mut xs: Vec<_> = (0..n).map(|i| i as f64).collect();
            xs[n - 2] += 0.75;
            let mut ys = xs.clone();
            ys[0] = -0.;
            ys[n - 2] = -0.;
            ys[n - 1] = 0.;
            let table = PropertyTable::new(&xs, &ys)?;
            assert!(table.direct);
            for x in [-1., 0., xs[n - 2] - 0.5, xs[n - 2], xs[n - 1], n as f64] {
                let expected = table.sample(x, xs.partition_point(|&k| k < x)).to_bits();
                assert_eq!(table.value(x)?.to_bits(), expected);
                assert_eq!(
                    PropertyTable::value_sorted(&xs, &ys, x)?.to_bits(),
                    expected
                );
            }
        }
        Ok(())
    }

    #[test]
    fn estimated_window_checks_both_edges_before_counting() -> Result<(), MaterialError> {
        // 中点恰好命中。两侧区间分别偏移到窗口边缘和窗口外。
        let knots = std::array::from_fn::<_, 257, _>(|i| {
            let j = (i % 128) as f64;
            i as f64 + j.min(128. - j) * 0.25
        });
        let table = PropertyTable::new(&knots, &knots)?;
        assert_eq!(table.inverse_step, 0.);
        for &k in &knots[1..256] {
            for x in [k.next_down(), k, k.next_up()] {
                let right = knots.partition_point(|&t| t < x);
                assert_eq!(table.locate(x), right);
                assert_eq!(PropertyTable::sorted_right(&knots, x), right);
            }
        }
        Ok(())
    }

    #[test]
    fn sorted_estimate_checks_original_interval() -> Result<(), MaterialError> {
        let mut knots = std::array::from_fn::<_, 129, _>(|i| i as f64);
        let mut values = knots.map(|x| x * x);
        values[64] = -0.;
        // 中点不变，局部节点偏移使估算落入错误区间。
        knots[32] += 0.75;
        knots[96] -= 0.75;
        for extreme in [false, true] {
            if extreme {
                knots[0] = -f64::MAX;
                knots[128] = f64::MAX;
            }
            let table = PropertyTable::new(&knots, &values)?;
            for &k in &knots[1..128] {
                for x in [k.next_down(), k, k.next_up(), k + 0.5] {
                    assert_eq!(
                        PropertyTable::value_sorted(&knots, &values, x)?.to_bits(),
                        table.value(x)?.to_bits(),
                        "x={x}"
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn sorted_query_checks_shape_before_coordinate() {
        for (xs, ys) in [
            (&[][..], &[][..]),
            (&[], &[1., 2.]),
            (&[1., 2.], &[1.]),
            (&[1.], &[1., 2.]),
        ] {
            assert_eq!(
                PropertyTable::value_sorted(xs, ys, f64::NAN),
                Err(MaterialError::TableLength {
                    knots: xs.len(),
                    values: ys.len()
                })
            );
        }
        for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                PropertyTable::value_sorted(&[], &[1.], x),
                Err(MaterialError::InvalidInput("x"))
            );
        }
    }

    #[test]
    fn single_query_checks_the_whole_table_before_x() {
        let mut knots: Vec<_> = (0..259).map(f64::from).collect();
        let mut values = [1.; 259];
        values[258] = f64::INFINITY;
        assert_eq!(
            PropertyTable::value_once(&knots, &values, -1.),
            Err(MaterialError::InvalidValue { index: 258 })
        );
        knots[257] = knots[256];
        for (xs, ys, error) in [
            (
                &[][..],
                &[][..],
                MaterialError::TableLength {
                    knots: 0,
                    values: 0,
                },
            ),
            (
                &[0., f64::NAN, 2.],
                &[f64::NAN; 3],
                MaterialError::InvalidKnot { index: 1 },
            ),
            (&knots, &values, MaterialError::InvalidKnot { index: 257 }),
            (
                &[1., 2.],
                &values[257..],
                MaterialError::InvalidValue { index: 1 },
            ),
            (&[], &[2.], MaterialError::InvalidInput("x")),
        ] {
            assert_eq!(PropertyTable::value_once(xs, ys, f64::NAN), Err(error));
        }
        assert_eq!(
            PropertyTable::value_once(&knots, &values, -1.),
            Err(MaterialError::InvalidKnot { index: 257 })
        );
    }

    #[test]
    fn short_tables_preserve_validation_order() -> Result<(), MaterialError> {
        for (knots, values, error) in [
            (
                &[0., 0.][..],
                &[f64::NAN, 1.][..],
                MaterialError::InvalidKnot { index: 1 },
            ),
            (
                &[0., f64::INFINITY][..],
                &[0., 1.][..],
                MaterialError::InvalidKnot { index: 1 },
            ),
            (
                &[f64::NAN, 1.][..],
                &[0., 1.][..],
                MaterialError::InvalidKnot { index: 0 },
            ),
            (
                &[0., 1.][..],
                &[0., f64::NAN][..],
                MaterialError::InvalidValue { index: 1 },
            ),
            (
                &[0., 1., 1.][..],
                &[0., f64::NAN, 1.][..],
                MaterialError::InvalidKnot { index: 2 },
            ),
        ] {
            assert_eq!(PropertyTable::new(knots, values).err(), Some(error));
            assert_eq!(
                PropertyTable::value_once(knots, values, f64::NAN),
                Err(error)
            );
        }
        for n in [15, 16, 17] {
            let knots: Vec<_> = (0..n).map(f64::from).collect();
            let mut values = knots.clone();
            let index = values.len() - 2;
            values[index] = f64::NEG_INFINITY;
            values[index + 1] = f64::NAN;
            assert_eq!(
                PropertyTable::value_once(&knots, &values, f64::NAN),
                Err(MaterialError::InvalidValue { index })
            );
            assert_eq!(
                PropertyTable::new(&knots, &values).err(),
                Some(MaterialError::InvalidValue { index })
            );
        }
        let table = PropertyTable::new(&[0., 1.], &[-0., 2.])?;
        assert_eq!(table.value(0.)?.to_bits(), (-0_f64).to_bits());
        assert_eq!(table.value(0.5)?, 1.);
        Ok(())
    }

    #[test]
    fn batch_queries_preserve_scalar_bits_and_order() -> Result<(), MaterialError> {
        let xs = [0., 1., 2., 3., 4., 5., 6., 100.];
        let ys = [-0., -f64::MAX, f64::MAX, 3., 4., 5., 6., 7.];
        // 先沿相邻区间往返，再远跳两次，覆盖八路查找、表外、重复及尾部。
        let queries = [
            0.5, 1.5, 1., 5., 1., 1., -1., 0., 101., 1.5, 3.5, 100., 5.5, 2.,
        ];
        for table in [
            PropertyTable::new(&[], &ys[..1])?,
            PropertyTable::new(&xs[..7], &ys[..7])?,
            PropertyTable::new(&xs, &ys)?,
        ] {
            let mut out = [0.; 14];
            table.values_into(&queries, &mut out)?;
            for (x, y) in queries.into_iter().zip(out) {
                assert_eq!(y.to_bits(), table.value(x)?.to_bits());
            }
            table.values_into(&[], &mut [])?;
        }
        Ok(())
    }

    #[test]
    fn unordered_regular_batches_match_scalar_at_boundaries() -> Result<(), MaterialError> {
        let knots: Vec<_> = (0..257).map(|i| 260. + 0.1 * f64::from(i)).collect();
        let values: Vec<_> = (0..257)
            .map(|i| {
                if i % 3 == 0 {
                    -0.
                } else {
                    f64::from(i) * 1e100
                }
            })
            .collect();
        let table = PropertyTable::new(&knots, &values)?;
        assert_ne!(table.inverse_step, 0.);
        let mut queries = vec![-f64::MAX, f64::MAX];
        for i in 0..knots.len() {
            let k = knots[(i * 137) % knots.len()];
            queries.extend([k, k.next_down(), k.next_up(), k + 0.025]);
        }
        for length in [0, 1, 2, 3, 4, 5, 1024, queries.len()] {
            let mut out = vec![f64::NAN; length];
            table.values_into(&queries[..length], &mut out)?;
            for (&x, y) in queries.iter().zip(out) {
                assert_eq!(y.to_bits(), table.value(x)?.to_bits(), "x={x}");
            }
        }
        let mut out = vec![42.; queries.len()];
        queries[7] = f64::NAN;
        queries[1024] = f64::INFINITY;
        assert_eq!(
            table.values_into(&queries, &mut out),
            Err(MaterialError::InvalidQuery { index: 7 })
        );
        assert!(out.iter().all(|&x| x == 42.));
        Ok(())
    }

    #[test]
    fn invalid_queries_leave_output_untouched() -> Result<(), MaterialError> {
        let table = PropertyTable::new(&[], &[7.])?;
        let mut queries = [0.; 1027];
        queries[1024] = f64::INFINITY;
        queries[1026] = f64::NAN;
        let mut out = [1.; 1027];
        assert_eq!(
            table.values_into(&queries, &mut out[..2]),
            Err(MaterialError::QueryLength {
                queries: 1027,
                output: 2
            })
        );
        assert_eq!(
            table.values_into(&queries, &mut out),
            Err(MaterialError::InvalidQuery { index: 1024 })
        );
        assert_eq!(out, [1.; 1027]);
        Ok(())
    }

    #[test]
    fn interval_lookup_includes_clamped_and_exact_endpoints() -> Result<(), MaterialError> {
        let t = PropertyTable::new(&[0., 2., 4.], &[2., 6., 4.])?;
        for (a, b, area) in [
            (-3., -1., 4.),
            (-1., 0., 2.),
            (0.5, 1.5, 4.),
            (1., 2., 5.),
            (2., 4., 10.),
            (5., 7., 8.),
        ] {
            assert_eq!(t.integral(a, b)?, area);
            assert_eq!(t.integral(b, a)?, -area);
        }
        Ok(())
    }

    #[test]
    fn uniform_table_checks_candidates_and_falls_back() -> Result<(), MaterialError> {
        for step in [49., f64::from_bits(2042_u64 << 52), f64::from_bits(1)] {
            let xs = std::array::from_fn::<_, 41, _>(|i| (i as f64 - 20.) * step);
            let table = PropertyTable::new(&xs, &xs)?;
            for &k in &xs[1..40] {
                for x in [k.next_down(), k, k.next_up()] {
                    assert_eq!(table.locate(x), xs.partition_point(|&v| v < x));
                }
            }
            assert_eq!(table.value(xs[39])?, xs[39]);
        }
        Ok(())
    }

    #[test]
    fn estimated_position_still_obeys_original_knots() -> Result<(), MaterialError> {
        let mut xs = std::array::from_fn::<_, 33, _>(|i| i as f64 * 0.1);
        xs[2] -= 0.045;
        xs[30] += 0.045;
        let table = PropertyTable::new(&xs, &xs)?;
        assert!(table.inverse_step > 0.);
        for x in [
            xs[2],
            xs[2].next_up(),
            0.197,
            3.002,
            xs[30].next_down(),
            xs[30],
        ] {
            assert_eq!(table.locate(x), xs.partition_point(|&k| k < x));
            assert_eq!(table.value(x)?, x);
        }
        Ok(())
    }

    #[test]
    fn one_step_offsets_preserve_node_order_and_integrals() -> Result<(), MaterialError> {
        // 中点恰好偏离一个平均步长，正向偏移时精确命中节点也可能回退二分。
        for xs in [
            [0., 6., 12., 14., 16.],
            [0., 2., 4., 10., 16.],
            [0., 4., 12., 14., 16.],
        ] {
            let table = PropertyTable::new(&xs, &xs)?;
            let ys = [5., -0., -7., 3., 11.];
            let varied = PropertyTable::new(&xs, &ys)?;
            assert_eq!(varied.direct, xs[1] == 4.);
            for k in xs {
                let queries = [k.next_down(), k, k.next_up()];
                let mut output = [0.; 3];
                varied.values_into(&queries, &mut output)?;
                for (x, y) in queries.into_iter().zip(output) {
                    let expected = varied.sample(x, xs.partition_point(|&t| t < x)).to_bits();
                    assert_eq!(varied.value(x)?.to_bits(), expected);
                    assert_eq!(y.to_bits(), expected);
                }
            }
            assert!(table.inverse_step > 0.);
            for &k in &xs[1..4] {
                for x in [k.next_down(), k, k.next_up()] {
                    assert_eq!(table.locate(x), xs.partition_point(|&v| v < x));
                }
            }
            assert_eq!(table.integral(1., 15.)?, 112.);
            assert_eq!(table.integral(15., 1.)?, -112.);
        }
        let xs = [0., 7., 14., 15., 16.];
        assert_eq!(PropertyTable::new(&xs, &xs)?.inverse_step, 0.);
        Ok(())
    }

    #[test]
    fn validation_reports_the_first_error_in_the_first_invalid_column() {
        let mut xs: Vec<_> = (0..1030).map(f64::from).collect();
        let mut ys = xs.clone();
        ys[1026] = f64::NAN;
        ys[1027] = f64::INFINITY;
        assert_eq!(
            PropertyTable::new(&xs, &ys).err(),
            Some(MaterialError::InvalidValue { index: 1026 })
        );
        xs[1028] = f64::NAN;
        xs[1029] = f64::INFINITY;
        assert_eq!(
            PropertyTable::new(&xs, &ys).err(),
            Some(MaterialError::InvalidKnot { index: 1028 })
        );
    }

    #[test]
    fn short_and_blocked_checks_agree_at_the_cutoff() -> Result<(), MaterialError> {
        for n in [127, 128, 129, 130, 257] {
            let mut knots: Vec<_> = (0..n).map(|i| i as f64).collect();
            let mut values = knots.clone();
            let table = PropertyTable::new(&knots, &values)?;
            assert_eq!(table.inverse_step, 1.);
            values[0] = f64::NAN;
            knots[n - 1] = f64::INFINITY;
            assert_eq!(
                PropertyTable::new(&knots, &values).err(),
                Some(MaterialError::InvalidKnot { index: n - 1 })
            );
            knots[n - 2] = knots[n - 3];
            assert_eq!(
                PropertyTable::new(&knots, &values).err(),
                Some(MaterialError::InvalidKnot { index: n - 2 })
            );
        }
        Ok(())
    }

    #[test]
    fn irregular_knots_still_check_later_blocks_before_values() -> Result<(), MaterialError> {
        let mut xs = std::array::from_fn::<_, 259, _>(|i| (i * i) as f64);
        let mut ys = xs;
        let table = PropertyTable::new(&xs, &ys)?;
        assert_eq!(table.value(40_001.)?, 40_001.);
        ys[0] = f64::NAN;
        for index in [258, 256, 129, 128] {
            xs[index] = xs[index - 1];
            assert_eq!(
                PropertyTable::new(&xs, &ys).err(),
                Some(MaterialError::InvalidKnot { index })
            );
        }
        Ok(())
    }

    #[test]
    fn constant_with_or_without_knot() -> Result<(), MaterialError> {
        for knots in [&[][..], &[300.][..]] {
            let table = PropertyTable::new(knots, &[5.])?;
            assert_eq!(table.value(-1.)?, 5.);
            assert_eq!(table.value(400.)?, 5.);
            assert_eq!(table.integral(380., 300.)?, -400.);
        }
        Ok(())
    }

    #[test]
    fn clipped_segments_and_constant_extensions() -> Result<(), MaterialError> {
        // 温度 K，比热容 J/(kg·K)，积分为单位质量焓差 J/kg。
        let table = PropertyTable::new(&[300., 400., 600.], &[1000., 1200., 1000.])?;
        for (x, y) in [
            (250., 1000.),
            (350., 1100.),
            (400., 1200.),
            (500., 1100.),
            (700., 1000.),
        ] {
            assert_eq!(table.value(x)?, y);
        }
        assert_eq!(table.integral(350., 500.)?, 172_500.);
        assert_eq!(table.integral(500., 350.)?, -172_500.);
        assert_eq!(table.integral(250., 700.)?, 480_000.);
        assert_eq!(table.integral(400., 400.)?, 0.);
        Ok(())
    }

    #[test]
    fn endpoint_queries_preserve_original_signed_zeros() -> Result<(), MaterialError> {
        let table = PropertyTable::new(&[-1., 0., 1.], &[-0., 1., 0.])?;
        for x in [-f64::MAX, -1.] {
            assert_eq!(table.value(x)?.to_bits(), (-0_f64).to_bits());
            assert_eq!(table.value(-x)?.to_bits(), 0_f64.to_bits());
        }
        assert_eq!(table.value(0.)?, 1.);
        Ok(())
    }

    #[test]
    fn rejects_invalid_tables_and_queries() -> Result<(), MaterialError> {
        for (x, y) in [
            (&[][..], &[][..]),
            (&[1.][..], &[2., 3.][..]),
            (&[][..], &[1., 2.][..]),
        ] {
            assert_eq!(
                PropertyTable::new(x, y).err(),
                Some(MaterialError::TableLength {
                    knots: x.len(),
                    values: y.len()
                })
            );
        }
        for x in [2., f64::NAN, f64::INFINITY] {
            assert_eq!(
                PropertyTable::new(&[0., 1., 2., x], &[f64::NAN; 4]).err(),
                Some(MaterialError::InvalidKnot { index: 3 })
            );
        }
        for x in [0., -1., f64::INFINITY, f64::NAN] {
            assert_eq!(
                PropertyTable::new(&[0., x], &[1., 2.]).err(),
                Some(MaterialError::InvalidKnot { index: 1 })
            );
        }
        assert_eq!(
            PropertyTable::new(&[], &[f64::NAN]).err(),
            Some(MaterialError::InvalidValue { index: 0 })
        );
        let table = PropertyTable::new(&[], &[1.])?;
        assert_eq!(table.value(f64::NAN), Err(MaterialError::InvalidInput("x")));
        assert_eq!(
            table.integral(f64::INFINITY, 0.),
            Err(MaterialError::InvalidInput("from"))
        );
        assert_eq!(
            table.integral(0., f64::NEG_INFINITY),
            Err(MaterialError::InvalidInput("to"))
        );
        Ok(())
    }

    #[test]
    fn cancellation_keeps_small_coordinates_and_nodal_values() -> Result<(), MaterialError> {
        let identity = PropertyTable::new(&[-1e20, 1e20], &[-1e20, 1e20])?;
        assert_eq!(identity.value(1.)?, 1.);
        assert_eq!(identity.integral(0., 1.)?, 0.5);
        let table = PropertyTable::new(&[0., 1., 2.], &[1e18, 1., -1e18])?;
        assert_eq!(table.integral(0., 2.)?, 1.);
        assert_eq!(table.integral(2., 0.)?, -1.);
        Ok(())
    }

    #[test]
    fn finite_results_across_extreme_scales() -> Result<(), MaterialError> {
        const M: f64 = f64::MAX;
        let table = PropertyTable::new(&[-M, M], &[-M, M])?;
        assert_eq!(table.value(0.)?, 0.);
        // 分别让坐标跨度和物性差溢出，查询点避开跨零区间的中点。
        let wide = PropertyTable::new(&[-M, M], &[0., 4.])?;
        assert_eq!(wide.value(-M * 0.5)?, 1.);
        assert_eq!(wide.value(M * 0.5)?, 3.);
        let steep = PropertyTable::new(&[0., 4.], &[-M, M])?;
        assert_eq!(steep.value(1.)?, -M * 0.75 + M * 0.25);
        assert_eq!(table.integral(-M, M)?, 0.);
        assert_eq!(PropertyTable::new(&[], &[0.5])?.integral(-M, M)?, M);
        assert_eq!(PropertyTable::new(&[], &[M])?.integral(0., 1.)?, M);
        assert_eq!(
            PropertyTable::new(&[], &[M])?.integral(0., 2.),
            Err(MaterialError::NumericRange)
        );
        assert_eq!(PropertyTable::new(&[-M, 0.], &[-M, 0.])?.value(-1.)?, -1.);
        let tiny = f64::from_bits(1);
        assert_eq!(PropertyTable::new(&[0., M], &[0., M])?.value(tiny)?, tiny);
        assert_eq!(
            PropertyTable::new(&[0., 0.25], &[0., 0.25])?.value(tiny)?,
            tiny
        );
        assert_eq!(
            PropertyTable::new(&[0., 2.], &[0., tiny])?.integral(0., 2.)?,
            tiny
        );
        Ok(())
    }
}
