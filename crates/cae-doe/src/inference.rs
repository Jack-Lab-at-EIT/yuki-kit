//! 中心 F 分布上尾与双侧等尾置信区间。假设样本独立且来自正态总体。
//!
//! ```
//! use cae_doe::inference::{FisherF, mean_interval};
//!
//! let f = FisherF::new(2, 2)?;
//! assert!((f.survival(3.)? - 0.25).abs() < 1e-14);
//! let ci = mean_interval(10., 2., 25, 0.95)?;
//! assert!(ci.lower < 10. && ci.upper > 10.);
//! # Ok::<(), cae_doe::inference::Error>(())
//! ```

use std::fmt;

/// 统计量、样本或求值错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 分子与分母自由度均须大于零。
    Degrees,
    /// F 统计量为负或 NaN。
    Statistic,
    /// 置信水平或尾概率须在开区间 (0, 1) 内。
    Probability,
    /// 样本数、均值、标准差或方差比无效。
    Sample,
    /// 结果超出支持的浮点范围。
    NumericRange,
    /// 连分式未在迭代上限内收敛。
    NoConvergence,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Degrees => "degrees of freedom must be positive",
            Self::Statistic => "expected a nonnegative F statistic",
            Self::Probability => "probability must lie strictly between zero and one",
            Self::Sample => "invalid sample statistics",
            Self::NumericRange => "result outside floating-point range",
            Self::NoConvergence => "incomplete beta fraction did not converge",
        })
    }
}
impl std::error::Error for Error {}

/// 可复用的中心 F 分布，预先计算与自由度有关的归一化常数。
#[derive(Clone, Copy, Debug)]
pub struct FisherF {
    a: f64,
    b: f64,
    log_norm: f64,
}

// log Γ(x) 减去 Stirling 主项。小参数先用 Γ(x+1) = xΓ(x) 平移。
fn correction(mut x: f64) -> f64 {
    let mut c = 0.;
    while x < 10. {
        c += (x + 0.5) * x.recip().ln_1p() - 1.;
        x += 1.;
    }
    let t = 1. / (x * x);
    c + (1. / 12.
        + t * (-1. / 360.
            + t * (1. / 1260. + t * (-1. / 1680. + t * (1. / 1188. - t * 691. / 360360.)))))
        / x
}

impl FisherF {
    /// 依次传入分子、分母自由度，拒绝零。
    pub fn new(numerator: u32, denominator: u32) -> Result<Self, Error> {
        if numerator == 0 || denominator == 0 {
            return Err(Error::Degrees);
        }
        let (a, b) = (f64::from(denominator) * 0.5, f64::from(numerator) * 0.5);
        let log_norm = 0.5 * (a * b / ((a + b) * std::f64::consts::TAU)).ln() + correction(a + b)
            - correction(a)
            - correction(b);
        Ok(Self { a, b, log_norm })
    }

    /// P(F ≥ f)。正无穷返回零，无法表示的极小概率可舍入到零。
    ///
    /// # Errors
    /// 拒绝负数及 NaN，连分式不收敛或计算越界时返回错误。
    pub fn survival(&self, f: f64) -> Result<f64, Error> {
        if f.is_nan() || f < 0. {
            return Err(Error::Statistic);
        }
        if f == 0. {
            return Ok(1.);
        }
        if f.is_infinite() {
            return Ok(0.);
        }
        let (upper, log_tail, _) = self.log_branch(f)?;
        Ok(if upper {
            log_tail.exp()
        } else {
            -log_tail.exp_m1()
        })
    }

    // 返回连分式所在侧、对数概率和对数密度因子。逆分位直接比较对数，避免接近 1 的尾概率舍入。
    fn log_branch(&self, f: f64) -> Result<(bool, f64, f64), Error> {
        let (a, b) = (self.a, self.b);
        if f == 1. && a == b {
            return Ok((true, -std::f64::consts::LN_2, self.log_norm));
        }
        // x = a/(a+bf)。分母同时缩放，保留 x 和 1−x 中较小的一端。
        let (u, v, delta) = if f > 1. {
            (a / f, b, (f - 1.) / f)
        } else {
            (a, b * f, f - 1.)
        };
        let den = u + v;
        let (x, y) = (u / den, v / den);
        // 相对于 Beta 密度主项取对数，避免大自由度下相减两个巨量。
        let dx = -delta * (b / den);
        let dy = delta * (a / den);
        let lx = if dx < -0.5 {
            ((a + b) / den).ln() - f.ln()
        } else {
            dx.ln_1p()
        };
        let ly = if dy < -0.5 {
            ((a + b) / den).ln() + f.ln()
        } else {
            dy.ln_1p()
        };
        let log_factor = self.log_norm + (a * lx + b * ly);
        let direct = x <= (a + 1.) / (a + b + 2.);
        let (p, q, z, w) = if direct { (a, b, x, y) } else { (b, a, y, x) };
        let log_tail = log_factor + fraction(p, q, z, w)?.ln() - p.ln();
        if !log_tail.is_finite() {
            return Err(Error::NumericRange);
        }
        Ok((direct, log_tail.min(0.), log_factor))
    }

    /// 由开区间内的上尾概率反求临界值。极小概率优先直接比较上尾。
    ///
    /// # Errors
    /// 概率无效、分位点不可表示或上尾求值失败。
    pub fn critical_value(&self, probability: f64) -> Result<f64, Error> {
        check_probability(probability)?;
        self.quantile(probability.ln(), (-probability).ln_1p())
    }

    fn quantile(&self, log_upper: f64, log_lower: f64) -> Result<f64, Error> {
        // 关于 ln(F) 的尾概率导数为 ±exp(log_factor)，可复用连分式前的因子。
        // 只在括区内尝试有限次牛顿步，随后按正浮点位序二分至相邻浮点数。
        let (mut lo, mut hi) = (0, f64::INFINITY.to_bits());
        let mut mid = 1_f64.to_bits();
        let mut remaining = 12;
        while hi - lo > 1 {
            let f = f64::from_bits(mid);
            let (upper, log_tail, log_factor) = self.log_branch(f)?;
            let residual = if upper {
                log_tail - log_upper
            } else {
                log_lower - log_tail
            };
            if residual > 0. {
                lo = mid;
            } else {
                hi = mid;
            }
            if remaining > 0 && hi - lo > 1 {
                remaining -= 1;
                let step = residual * (log_tail - log_factor).exp();
                // 限制单步尺度，舍入停滞时检查相邻值。
                let next = (f * step.clamp(-2., 2.).exp()).to_bits();
                let next = if next != mid {
                    next
                } else if residual > 0. {
                    mid + 1
                } else {
                    mid - 1
                };
                if lo < next && next < hi {
                    mid = next;
                    continue;
                }
            }
            mid = lo + (hi - lo) / 2;
        }
        if hi == f64::INFINITY.to_bits() || lo == 0 {
            return Err(Error::NumericRange);
        }
        Ok(f64::from_bits(hi))
    }
}

// 不完全 Beta 连分式。奇偶两项成对更新，每步维护相邻收敛分数之比。
fn fraction(a: f64, b: f64, x: f64, y: f64) -> Result<f64, Error> {
    fn nonzero(x: f64) -> f64 {
        if x.abs() < 1e-290 {
            1e-290_f64.copysign(x)
        } else {
            x
        }
    }
    // 合并相邻两层。将 1 + 奇数项拆为 y 和剩余项，避免 x 接近 1 时丢失低位。
    let mut c = f64::INFINITY;
    let mut d = nonzero(y + x * ((1. - b) / (a + 1.))).recip();
    let mut h = d;
    let mut previous = -(a + b) * x / (a + 1.);
    for i in 1..=16384 {
        let m = f64::from(i);
        let k = a + 2. * m;
        let even = m * (b - m) * x / ((k - 1.) * k);
        let den = k * (k + 1.);
        let remainder = a * (2. * m + 1. - b) + m * (3. * m + 2. - b);
        let diagonal = y + x * (remainder / den) + even;
        let numerator = -previous * even;
        d = nonzero(diagonal + numerator * d).recip();
        c = nonzero(diagonal + numerator / c);
        let change = c * d;
        h *= change;
        previous = -(a + m) * (a + b + m) * x / den;
        if (change - 1.).abs() <= 4. * f64::EPSILON {
            return Ok(h);
        }
    }
    Err(Error::NoConvergence)
}

fn check_probability(p: f64) -> Result<(), Error> {
    if p > 0. && p < 1. {
        Ok(())
    } else {
        Err(Error::Probability)
    }
}

/// 双侧置信区间，两端均使用统计量的原单位。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Interval {
    /// 下限。
    pub lower: f64,
    /// 上限。
    pub upper: f64,
}

/// 未知总体方差的均值区间。std_dev 为用 n−1 作分母的样本标准差。
/// 样本须独立同分布且总体正态。利用 t² 服从 F(1,n−1)。
///
/// # Errors
/// 样本少于两个、均值或标准差非有限、标准差为负、置信水平无效或求值失败。
pub fn mean_interval(mean: f64, std_dev: f64, n: u32, confidence: f64) -> Result<Interval, Error> {
    check_probability(confidence)?;
    if n < 2 || !mean.is_finite() || !std_dev.is_finite() || std_dev < 0. {
        return Err(Error::Sample);
    }
    if std_dev == 0. {
        return Ok(Interval {
            lower: mean,
            upper: mean,
        });
    }
    let t = FisherF::new(1, n - 1)?
        .quantile((-confidence).ln_1p(), confidence.ln())?
        .sqrt();
    let half = std_dev * (t / f64::from(n).sqrt());
    let (lower, upper) = (mean - half, mean + half);
    if !lower.is_finite() || !upper.is_finite() {
        return Err(Error::NumericRange);
    }
    Ok(Interval { lower, upper })
}

/// 两个独立正态样本的总体方差比区间。ratio 为两个样本方差之比，
/// 样本量 n1、n2 按分子、分母顺序传入。
///
/// # Errors
/// 样本量小于二、方差比非正或非有限、置信水平无效或求值失败。
pub fn variance_ratio_interval(
    ratio: f64,
    n1: u32,
    n2: u32,
    confidence: f64,
) -> Result<Interval, Error> {
    check_probability(confidence)?;
    if n1 < 2 || n2 < 2 || !ratio.is_finite() || ratio <= 0. {
        return Err(Error::Sample);
    }
    let f = FisherF::new(n1 - 1, n2 - 1)?;
    let reverse = FisherF {
        a: f.b,
        b: f.a,
        ..f
    };
    let tail = (1. - confidence) * 0.5;
    let lower = ratio / f.critical_value(tail)?;
    let upper = ratio * reverse.critical_value(tail)?;
    if lower <= 0. || lower > upper || !upper.is_finite() {
        return Err(Error::NumericRange);
    }
    Ok(Interval { lower, upper })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) {
        // 连分式和对数域求值的相对误差预算，包含极小尾概率。
        assert!(
            (actual / expected - 1.).abs() < 5e-12,
            "{actual:e} vs {expected:e}"
        );
    }

    #[test]
    fn analytic_tails_and_inverse() -> Result<(), Error> {
        let f = FisherF::new(2, 2)?;
        assert_eq!(f.survival(0.)?, 1.);
        assert_eq!(f.survival(f64::INFINITY)?, 0.);
        for x in [0.01, 1., 3., 1e100, 1e300] {
            close(f.survival(x)?, 1. / (1. + x));
        }
        for p in [1e-250, 0.05, 0.5, 0.95, 1. - f64::EPSILON / 2.] {
            close(f.critical_value(p)?, (1. - p) / p);
        }
        let cauchy = FisherF::new(1, 1)?;
        for x in [1e-100_f64, 0.1, 7., 1e300] {
            close(
                cauchy.survival(x)?,
                2. / std::f64::consts::PI * x.sqrt().recip().atan(),
            );
        }
        Ok(())
    }

    #[test]
    fn asymmetric_and_large_degrees() -> Result<(), Error> {
        let large = FisherF::new(u32::MAX, u32::MAX - 1)?;
        let critical = large.critical_value(0.05)?;
        assert!((1.0..1.001).contains(&critical));
        assert!((large.survival(critical)? - 0.05).abs() < 1e-10);
        // 独立高精度不完全 Beta 对照，含连分式自变量接近一的情形。
        close(
            FisherF::new(1, u32::MAX)?.survival(3.)?,
            0.08326451673534621,
        );
        close(
            FisherF::new(12, 20)?.survival(1e12)?,
            4.966412957762038e-115,
        );
        let f = FisherF::new(7, 11)?;
        for x in [0.1, 0.7, 2., 9.] {
            close(f.survival(x)? + FisherF::new(11, 7)?.survival(1. / x)?, 1.);
        }
        Ok(())
    }

    #[test]
    fn inverse_round_trip_and_order() -> Result<(), Error> {
        for (n, d) in [(1, 7), (7, 1), (2, 64), (25, 25), (1, 65536), (512, 3)] {
            let f = FisherF::new(n, d)?;
            let mut previous = f64::INFINITY;
            for p in [1e-100, 0.001, 0.05, 0.5, 0.99, 1. - f64::EPSILON] {
                let x = f.critical_value(p)?;
                assert!(x > 0. && x < previous);
                close(f.survival(x)?, p);
                previous = x;
            }
        }
        Ok(())
    }

    #[test]
    fn equal_tail_intervals() -> Result<(), Error> {
        let ci = mean_interval(10., 2., 25, 0.95)?;
        close(ci.lower, 9.17444057534879);
        close(ci.upper, 10.82555942465121);
        close(
            mean_interval(0., 2_f64.sqrt(), 2, 1e-18)?.upper,
            std::f64::consts::FRAC_PI_2 * 1e-18,
        );
        let ci = variance_ratio_interval(2., 10, 13, 0.95)?;
        close(ci.lower, 0.5820983270123512);
        close(ci.upper, 7.736440645686542);
        let reverse = variance_ratio_interval(0.5, 13, 10, 0.95)?;
        close(ci.lower * reverse.upper, 1.);
        assert_eq!(
            mean_interval(3., 0., 10, 0.95)?,
            Interval {
                lower: 3.,
                upper: 3.
            }
        );
        Ok(())
    }

    #[test]
    fn invalid_inputs_and_unrepresentable_bounds() -> Result<(), Error> {
        assert_eq!(FisherF::new(0, 1).err(), Some(Error::Degrees));
        let f = FisherF::new(1, 1)?;
        for x in [f64::NAN, -1.] {
            assert_eq!(f.survival(x), Err(Error::Statistic));
        }
        for p in [0., 1., f64::NAN] {
            assert_eq!(f.critical_value(p), Err(Error::Probability));
        }
        assert_eq!(f.critical_value(1e-200), Err(Error::NumericRange));
        assert_eq!(mean_interval(0., 1., 1, 0.5), Err(Error::Sample));
        assert_eq!(mean_interval(0., -1., 3, 0.5), Err(Error::Sample));
        assert_eq!(variance_ratio_interval(0., 2, 2, 0.5), Err(Error::Sample));
        assert_eq!(
            variance_ratio_interval(f64::MAX, 3, 3, 0.9),
            Err(Error::NumericRange)
        );
        Ok(())
    }
}
