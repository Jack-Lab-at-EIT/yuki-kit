//! 稳态剪切黏度。温度用 K，压力用 Pa，剪切速率用 s⁻¹，黏度用 Pa·s。
//! 两种模型共用 `η = η₀ / (1 + (η₀ γ̇ / τ*)^(1−n))`。
//! 当 n = 1 时幂项恒为 1，包括零剪切，返回 η₀ 的一半。

use crate::{
    DIRECT_EXP_LIMIT, MaterialError, check_state, parameter, positive_parameter, positive_result,
};

/// Cross-WLF 七参数模型。系数须有限，压力偏移和剪切速率限幅由调用方处理。
#[derive(Clone, Copy, PartialEq)]
pub struct CrossWlf {
    /// 剪切指数，范围 (0, 1]。等于 1 时任意剪切速率下均返回 η₀ 的一半。
    pub n: f64,
    /// 特征剪切应力 τ*，单位 Pa，须为正。
    pub tau_star_pa: f64,
    /// 参考黏度 D₁，单位 Pa·s，须为正。
    pub d1_pa_s: f64,
    /// 零压参考温度 D₂，单位 K。
    pub d2_k: f64,
    /// 参考温度的压力系数 D₃，单位 K/Pa。
    pub d3_k_per_pa: f64,
    /// 无量纲温移系数 A₁。
    pub a1: f64,
    /// 零压温移系数 A₂，单位 K。
    pub a2_k: f64,
}

impl CrossWlf {
    /// 返回剪切黏度。令 Δ = T − D₂，则 `η₀ = D₁ exp(−A₁ (Δ − D₃ p) / (A₂ + Δ))`。
    ///
    /// # Errors
    /// 温度不为正、压力或剪切速率为负、输入非有限、参数无效或数值越界时返回错误。
    /// A₂ + Δ 非正时返回 [MaterialError::WlfDenominator]。
    #[inline]
    pub fn viscosity(
        &self,
        temperature_k: f64,
        pressure_pa: f64,
        shear_rate_per_s: f64,
    ) -> Result<f64, MaterialError> {
        self.prepare(temperature_k, pressure_pa, shear_rate_per_s)?
            .evaluate(shear_rate_per_s)
    }

    /// 为同一温度（K）和压力（Pa）下的多次剪切黏度查询准备曲线。
    ///
    /// # Errors
    /// 返回 [Self::viscosity] 的状态和参数错误。结果范围在给定剪切速率后检查。
    #[inline]
    pub fn at_state(
        &self,
        temperature_k: f64,
        pressure_pa: f64,
    ) -> Result<ShearCurve, MaterialError> {
        // 零剪切率始终合法，曲线只缓存与速率无关的项。
        self.prepare(temperature_k, pressure_pa, 0.)
    }

    #[inline]
    fn prepare(
        &self,
        temperature_k: f64,
        pressure_pa: f64,
        rate: f64,
    ) -> Result<ShearCurve, MaterialError> {
        check_state(temperature_k, pressure_pa)?;
        positive_parameter("d1_pa_s", self.d1_pa_s)?;
        parameter("d2_k", self.d2_k)?;
        parameter("d3_k_per_pa", self.d3_k_per_pa)?;
        parameter("a1", self.a1)?;
        parameter("a2_k", self.a2_k)?;
        // 参考温度和 A₂ 的压力增量相同，在分母中直接抵消。
        let delta = temperature_k - self.d2_k;
        let denominator = self.a2_k + delta;
        if denominator <= 0. {
            return Err(MaterialError::WlfDenominator);
        }
        if !denominator.is_finite() {
            return Err(MaterialError::NumericRange);
        }
        let exponent = if self.a1 == 0. {
            0.
        } else {
            let shifted = self.d3_k_per_pa.mul_add(-pressure_pa, delta);
            -self.a1 * (shifted / denominator)
        };
        ShearCurve::new(self.d1_pa_s, exponent, self.n, self.tau_star_pa, rate)
    }
}

/// Modified Cross。系数须有限。
#[derive(Clone, Copy, PartialEq)]
pub struct ModifiedCross {
    /// 剪切指数，范围 (0, 1]。等于 1 时任意剪切速率下均返回 η₀ 的一半。
    pub n: f64,
    /// 特征剪切应力 τ*，单位 Pa，须为正。
    pub tau_star_pa: f64,
    /// 黏度系数 B，单位 Pa·s，须为正。
    pub b_pa_s: f64,
    /// 温度系数 Tb，单位 K，须为正。
    pub tb_k: f64,
    /// 黏度的压力系数 D，单位 Pa⁻¹。
    pub d_per_pa: f64,
}

impl ModifiedCross {
    /// 返回剪切黏度，其中 `η₀ = B exp(Tb / T + D p)`。
    ///
    /// # Errors
    /// 温度不为正、压力或剪切速率为负、输入非有限、参数无效或数值越界时返回错误。
    #[inline]
    pub fn viscosity(
        &self,
        temperature_k: f64,
        pressure_pa: f64,
        shear_rate_per_s: f64,
    ) -> Result<f64, MaterialError> {
        self.prepare(temperature_k, pressure_pa, shear_rate_per_s)?
            .evaluate(shear_rate_per_s)
    }

    /// 为同一温度（K）和压力（Pa）下的多次剪切黏度查询准备曲线。
    ///
    /// # Errors
    /// 返回 [Self::viscosity] 的状态和参数错误。结果范围在给定剪切速率后检查。
    #[inline]
    pub fn at_state(
        &self,
        temperature_k: f64,
        pressure_pa: f64,
    ) -> Result<ShearCurve, MaterialError> {
        // 零剪切率始终合法，曲线只缓存与速率无关的项。
        self.prepare(temperature_k, pressure_pa, 0.)
    }

    #[inline]
    fn prepare(
        &self,
        temperature_k: f64,
        pressure_pa: f64,
        rate: f64,
    ) -> Result<ShearCurve, MaterialError> {
        check_state(temperature_k, pressure_pa)?;
        positive_parameter("b_pa_s", self.b_pa_s)?;
        positive_parameter("tb_k", self.tb_k)?;
        parameter("d_per_pa", self.d_per_pa)?;
        let exponent = self
            .d_per_pa
            .mul_add(pressure_pa, self.tb_k / temperature_k);
        ShearCurve::new(self.b_pa_s, exponent, self.n, self.tau_star_pa, rate)
    }
}

/// 固定温压的剪切黏度曲线，保留原始指数供极端剪切比回退。
#[derive(Debug, Clone, Copy)]
pub struct ShearCurve {
    scale: f64,
    exponent: f64,
    zero: f64,
    n: f64,
    tau: f64,
}

impl ShearCurve {
    #[inline]
    fn new(scale: f64, exponent: f64, n: f64, tau: f64, rate: f64) -> Result<Self, MaterialError> {
        if !(n > 0. && n <= 1.) {
            return Err(MaterialError::InvalidParameter("n"));
        }
        positive_parameter("tau_star_pa", tau)?;
        check_rate(rate)?;
        // η₀ 超出正规数范围时，剪切后的结果仍可能可表示。
        let zero = if exponent.abs() <= DIRECT_EXP_LIMIT {
            scale * exponent.exp()
        } else {
            0.
        };
        Ok(Self {
            scale,
            exponent,
            zero,
            n,
            tau,
        })
    }

    /// 按剪切速率（s⁻¹）返回黏度（Pa·s）。
    ///
    /// # Errors
    /// 剪切速率为负、非有限或计算结果越界时返回错误。
    #[inline]
    pub fn viscosity(&self, rate: f64) -> Result<f64, MaterialError> {
        check_rate(rate)?;
        self.evaluate(rate)
    }

    #[inline]
    fn evaluate(&self, rate: f64) -> Result<f64, MaterialError> {
        let Self {
            scale,
            exponent,
            zero,
            n,
            tau,
        } = *self;
        if zero.is_normal() {
            if n == 1. {
                return Ok(zero * 0.5);
            }
            if rate == 0. {
                return Ok(zero);
            }
            // 次正规乘积再除以很小的 τ 会放大舍入误差。
            let product = zero * rate;
            let ratio = product / tau;
            if product.is_normal() && ratio.is_normal() {
                return positive_result(zero / (1. + ratio.powf(1. - n)));
            }
        }
        log_cross(scale.ln() + exponent, n, tau, rate)
    }
}

fn check_rate(rate: f64) -> Result<(), MaterialError> {
    if !rate.is_finite() || rate < 0. {
        return Err(MaterialError::InvalidInput("shear_rate_per_s"));
    }
    Ok(())
}

#[cold]
fn log_cross(log_zero: f64, n: f64, tau: f64, rate: f64) -> Result<f64, MaterialError> {
    let log_eta = if n == 1. {
        log_zero - std::f64::consts::LN_2
    } else if rate == 0. {
        log_zero
    } else {
        // 仅对非正数取指数。高剪切时先合并 ln(η₀) 的系数，
        // 即使 η₀ 本身溢出或 n 极小，也能保留剪切后的有限黏度。
        let log_ratio = rate.ln() - tau.ln();
        let power = (1. - n) * (log_zero + log_ratio);
        if power > 0. {
            n.mul_add(log_zero, -(1. - n) * log_ratio) - (-power).exp().ln_1p()
        } else {
            log_zero - power.exp().ln_1p()
        }
    };
    positive_result(log_eta.exp())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::E;

    // 400 K、100 MPa 下两个模型的 η₀ 均为 4 Pa·s，压力项分别使指数变为 −1 和 2。
    const WLF: CrossWlf = CrossWlf {
        n: 0.5,
        tau_star_pa: 16.,
        d1_pa_s: 4. * E,
        d2_k: 300.,
        d3_k_per_pa: 5e-7,
        a1: 4.,
        a2_k: 100.,
    };
    const MODIFIED: ModifiedCross = ModifiedCross {
        n: 0.5,
        tau_star_pa: 16.,
        b_pa_s: 4. / (E * E),
        tb_k: 400.,
        d_per_pa: 1e-8,
    };

    fn close(actual: f64, expected: f64) {
        // 对数值可达数百，允许指数还原放大对数运算末位的绝对误差。
        assert!(
            (actual / expected - 1.).abs() < 1e-12,
            "{actual} != {expected}"
        );
    }

    #[test]
    fn pressure_and_shear_have_separate_effects() -> Result<(), MaterialError> {
        close(WLF.viscosity(400., 0., 0.)?, 4. / E);
        close(MODIFIED.viscosity(400., 0., 0.)?, 4. / E);
        for (rate, expected) in [(0., 4.), (1., 8. / 3.), (4., 2.), (16., 4. / 3.)] {
            close(WLF.viscosity(400., 1e8, rate)?, expected);
            close(MODIFIED.viscosity(400., 1e8, rate)?, expected);
        }
        Ok(())
    }

    #[test]
    fn curves_reuse_state_across_shear_extremes() -> Result<(), MaterialError> {
        let wlf = WLF.at_state(400., 1e8)?;
        let modified = MODIFIED.at_state(400., 1e8)?;
        for rate in [-1., f64::NAN] {
            for curve in [wlf, modified] {
                assert_eq!(
                    curve.viscosity(rate),
                    Err(MaterialError::InvalidInput("shear_rate_per_s"))
                );
            }
        }
        // 两次独立的指数与幂运算允许有末位舍入差异。
        for rate in [-0., f64::from_bits(1), 1., 100., f64::MAX] {
            close(wlf.viscosity(rate)?, WLF.viscosity(400., 1e8, rate)?);
            close(
                modified.viscosity(rate)?,
                MODIFIED.viscosity(400., 1e8, rate)?,
            );
        }
        let bad = CrossWlf { n: 0., ..WLF };
        assert_eq!(
            bad.at_state(200., 0.).err(),
            Some(MaterialError::WlfDenominator)
        );
        assert_eq!(
            bad.viscosity(400., 0., -1.),
            Err(MaterialError::InvalidParameter("n"))
        );
        Ok(())
    }

    #[test]
    fn unit_exponent_includes_zero_rate() -> Result<(), MaterialError> {
        let model = CrossWlf { n: 1., ..WLF };
        for rate in [0., 1., f64::MAX] {
            close(model.viscosity(400., 1e8, rate)?, 2.);
        }
        Ok(())
    }

    #[test]
    fn large_zero_shear_value_can_thin_to_a_finite_result() -> Result<(), MaterialError> {
        let model = ModifiedCross {
            n: 0.25,
            tau_star_pa: 1.,
            b_pa_s: 1.,
            tb_k: 400_000.,
            ..MODIFIED
        };
        // η₀ = exp(1000) 无法表示，单位剪切下 η = exp(250)/(1 + exp(−750))。
        let curve = model.at_state(400., 0.)?;
        close(curve.viscosity(1.)?, 250_f64.exp());
        assert_eq!(curve.viscosity(0.), Err(MaterialError::NumericRange));
        assert_eq!(
            model.viscosity(400., 0., 0.),
            Err(MaterialError::NumericRange)
        );
        let small_n = ModifiedCross {
            n: 1e-18,
            tb_k: 4e20,
            ..model
        };
        close(small_n.viscosity(400., 0., 1.)?, E);
        Ok(())
    }

    #[test]
    fn extreme_shear_ratio_preserves_representable_viscosity() -> Result<(), MaterialError> {
        let model = CrossWlf {
            d1_pa_s: 1.,
            tau_star_pa: f64::MIN_POSITIVE,
            ..WLF
        };
        // η₀=1 且 n=1/2，分别开方避免先形成溢出的剪切比。
        let expected = f64::MIN_POSITIVE.sqrt() / f64::MAX.sqrt();
        close(model.viscosity(model.d2_k, 0., f64::MAX)?, expected);
        let model = CrossWlf {
            a1: 0.,
            d3_k_per_pa: f64::MAX,
            ..model
        };
        close(model.viscosity(400., 2., 0.)?, 1.);
        Ok(())
    }

    #[test]
    fn domain_errors_identify_the_state_or_coefficient() {
        for temperature in [199., 200.] {
            assert_eq!(
                WLF.viscosity(temperature, 0., 1.),
                Err(MaterialError::WlfDenominator)
            );
        }
        for rate in [-1., f64::NAN, f64::INFINITY] {
            assert_eq!(
                MODIFIED.viscosity(400., 0., rate),
                Err(MaterialError::InvalidInput("shear_rate_per_s"))
            );
        }
        for n in [0., 1.01, f64::NAN] {
            assert_eq!(
                CrossWlf { n, ..WLF }.viscosity(400., 0., 1.),
                Err(MaterialError::InvalidParameter("n"))
            );
        }
        assert_eq!(
            ModifiedCross {
                tau_star_pa: 0.,
                ..MODIFIED
            }
            .viscosity(400., 0., 0.),
            Err(MaterialError::InvalidParameter("tau_star_pa"))
        );
        assert_eq!(
            CrossWlf {
                d3_k_per_pa: f64::NAN,
                ..WLF
            }
            .viscosity(400., 0., 1.),
            Err(MaterialError::InvalidParameter("d3_k_per_pa"))
        );
        assert_eq!(
            WLF.viscosity(0., 0., 1.),
            Err(MaterialError::InvalidInput("temperature_k"))
        );
        assert_eq!(
            MODIFIED.viscosity(400., -1., 1.),
            Err(MaterialError::InvalidInput("pressure_pa"))
        );
    }
}
