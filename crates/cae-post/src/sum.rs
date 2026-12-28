//! 位移对齐和配对统计共用的补偿求和。

#[derive(Clone, Copy, Default)]
pub(super) struct Sum {
    hi: f64,
    lo: f64,
}
impl Sum {
    pub(super) fn add(&mut self, value: f64) {
        let next = self.hi + value;
        let (large, small) = if self.hi.abs() >= value.abs() {
            (self.hi, value)
        } else {
            (value, self.hi)
        };
        self.lo += (large - next) + small;
        self.hi = next;
    }
    // 归一化数据和有幅值回退的分块均值用 TwoSum 回收低位。
    // 串行坐标累加仍用上面的分支，避免反推加数时在极值附近溢出。
    pub(super) fn add_normalized(&mut self, value: f64) {
        let next = self.hi + value;
        let delta = next - self.hi;
        self.lo += (self.hi - (next - delta)) + (value - delta);
        self.hi = next;
    }
    // Kahan 补偿用于有相消检查的二阶矩，lo 与归并时的低位同号。
    pub(super) fn add_kahan(&mut self, value: f64) {
        let adjusted = value + self.lo;
        let next = self.hi + adjusted;
        self.lo = (self.hi - next) + adjusted;
        self.hi = next;
    }
    // 分块归并时分别累加主项与低位，避免在块边界提前舍入。
    pub(super) fn merge(&mut self, other: Self) {
        self.add(other.hi);
        self.add(other.lo);
    }
    pub(super) fn value(self) -> f64 {
        self.hi + self.lo
    }
}

#[cfg(test)]
mod tests {
    use super::Sum;

    #[test]
    fn unscaled_sum_keeps_small_terms_across_extreme_cancellation() {
        for terms in [[f64::MAX, 1., -f64::MAX], [1., -f64::MAX, f64::MAX]] {
            let mut sum = Sum::default();
            for term in terms {
                sum.add(term);
            }
            assert_eq!(sum.value(), 1.);
        }
    }

    #[test]
    fn normalized_sum_recovers_both_orders_of_cancellation() {
        // 两种顺序均将单次加法会舍去的贡献保留到大项相消之后。
        let tiny = f64::EPSILON / 4.;
        for terms in [[1., tiny, -1.], [tiny, -1., 1.]] {
            let mut sum = Sum::default();
            for value in terms {
                sum.add_normalized(value);
            }
            assert_eq!(sum.value(), tiny);
        }
    }
}
