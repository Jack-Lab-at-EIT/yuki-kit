//! 双域 Modified Tait 状态方程。模型不含负压延拓和结晶度混合。

use crate::{
    DIRECT_EXP_LIMIT, MaterialError, check_state, parameter, positive_parameter, positive_result,
};

/// 温度恰好等于压力修正后的相变温度时使用的分支。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionSide {
    /// 取固相，包含转变项。
    Solid,
    /// 取熔体，不计转变项。
    Melt,
}

/// 一相的零压比容和压力尺度参数。温差均相对零压相变温度。
#[derive(Clone, Copy)]
pub struct TaitBranch {
    /// 零温差下的比容，m³/kg。
    pub b1_m3_per_kg: f64,
    /// 比容温度斜率，m³/(kg·K)。
    pub b2_m3_per_kg_k: f64,
    /// 零温差下的压力尺度，Pa。
    pub b3_pa: f64,
    /// 压力尺度的温度衰减系数，1/K。
    pub b4_per_k: f64,
}

/// 十三个 SI 系数和显式的相界约定。调用方负责限定材料拟合的温压范围。
#[derive(Clone, Copy)]
pub struct ModifiedTait {
    /// 高温分支。
    pub melt: TaitBranch,
    /// 低温分支。
    pub solid: TaitBranch,
    /// 零压相变温度，K。
    pub b5_k: f64,
    /// 相变温度随压力变化的斜率，K/Pa。
    pub b6_k_per_pa: f64,
    /// 固相转变项幅值，m³/kg。零表示关闭转变项。
    pub b7_m3_per_kg: f64,
    /// 转变项温度系数，1/K。
    pub b8_per_k: f64,
    /// 转变项压力系数，1/Pa。
    pub b9_per_pa: f64,
    /// 相界等号的归属。
    pub at_transition: TransitionSide,
}

impl ModifiedTait {
    /// 计算指定温度（K）和压力（Pa）的比容（m³/kg）。不自动叠加大气压。
    /// 先计算 `b5 + b6 * p`，再与温度比较，相等时取 [Self::at_transition]。
    ///
    /// # Errors
    /// 温度须为正，压力非负，输入和系数须有限，两个分支的 b1、b3 和公共
    /// b5 须为正。相变温度越界、基准比容或压缩因子非正、结果越界时返回错误。
    #[inline]
    pub fn specific_volume(
        &self,
        temperature_k: f64,
        pressure_pa: f64,
    ) -> Result<f64, MaterialError> {
        check_state(temperature_k, pressure_pa)?;
        self.validate()?;
        self.volume_at(temperature_k, pressure_pa)
    }

    fn volume_at(&self, temperature_k: f64, pressure_pa: f64) -> Result<f64, MaterialError> {
        let boundary = positive_result(self.b5_k + self.b6_k_per_pa * pressure_pa)?;
        let solid = temperature_k < boundary
            || (temperature_k == boundary && self.at_transition == TransitionSide::Solid);
        let branch = if solid { self.solid } else { self.melt };
        let dt = temperature_k - self.b5_k;
        let base = positive_result(branch.b2_m3_per_kg_k.mul_add(dt, branch.b1_m3_per_kg))?;
        // 常规压力直接计算 (p/b3) exp(b4 Δ)，省去两次对数运算。
        // 若压力比或温度因子先越界，合并指数后再求值。
        let compression = if pressure_pa == 0. {
            1.
        } else {
            let ratio = pressure_pa / branch.b3_pa;
            let exponent = branch.b4_per_k * dt;
            let adjusted = if ratio.is_normal() && exponent.abs() <= DIRECT_EXP_LIMIT {
                ratio * exponent.exp()
            } else {
                branch
                    .b4_per_k
                    .mul_add(dt, pressure_pa.ln() - branch.b3_pa.ln())
                    .exp()
            };
            positive_result(1. - 0.0894 * adjusted.ln_1p())?
        };
        let extra = if solid && self.b7_m3_per_kg != 0. {
            let exponent = self.b8_per_k.mul_add(dt, -self.b9_per_pa * pressure_pa);
            if !exponent.is_finite() {
                return Err(MaterialError::NumericRange);
            }
            // 常规尺度直接相乘，指数为零时精确保留幅值。指数本身越界时
            // 在对数域合并幅值，避免可表示的转变项提前溢出或下溢。
            if exponent == 0. {
                self.b7_m3_per_kg
            } else if exponent.abs() <= DIRECT_EXP_LIMIT {
                self.b7_m3_per_kg * exponent.exp()
            } else {
                (self.b7_m3_per_kg.abs().ln() + exponent)
                    .exp()
                    .copysign(self.b7_m3_per_kg)
            }
        } else {
            0.
        };
        positive_result(base.mul_add(compression, extra))
    }

    /// 计算密度（kg/m³）。温度用 K，压力用 Pa。
    ///
    /// # Errors
    /// 除 [Self::specific_volume] 的错误外，倒数超出可表示范围也返回错误。
    #[inline]
    pub fn density(&self, temperature_k: f64, pressure_pa: f64) -> Result<f64, MaterialError> {
        positive_result(self.specific_volume(temperature_k, pressure_pa)?.recip())
    }

    #[inline]
    fn validate(&self) -> Result<(), MaterialError> {
        for (branch, names) in [
            (
                self.melt,
                [
                    "melt.b1_m3_per_kg",
                    "melt.b2_m3_per_kg_k",
                    "melt.b3_pa",
                    "melt.b4_per_k",
                ],
            ),
            (
                self.solid,
                [
                    "solid.b1_m3_per_kg",
                    "solid.b2_m3_per_kg_k",
                    "solid.b3_pa",
                    "solid.b4_per_k",
                ],
            ),
        ] {
            positive_parameter(names[0], branch.b1_m3_per_kg)?;
            parameter(names[1], branch.b2_m3_per_kg_k)?;
            positive_parameter(names[2], branch.b3_pa)?;
            parameter(names[3], branch.b4_per_k)?;
        }
        positive_parameter("b5_k", self.b5_k)?;
        parameter("b6_k_per_pa", self.b6_k_per_pa)?;
        parameter("b7_m3_per_kg", self.b7_m3_per_kg)?;
        parameter("b8_per_k", self.b8_per_k)?;
        parameter("b9_per_pa", self.b9_per_pa)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MELT: TaitBranch = TaitBranch {
        b1_m3_per_kg: 0.001,
        b2_m3_per_kg_k: 1e-6,
        b3_pa: 1e8,
        b4_per_k: 0.,
    };
    const MODEL: ModifiedTait = ModifiedTait {
        melt: MELT,
        solid: TaitBranch {
            b1_m3_per_kg: 0.0008,
            ..MELT
        },
        b5_k: 400.,
        b6_k_per_pa: 2e-7,
        b7_m3_per_kg: 0.00005,
        b8_per_k: 0.05,
        b9_per_pa: 1e-8,
        at_transition: TransitionSide::Melt,
    };
    fn close(actual: f64, expected: f64) {
        // 对数、指数及融合乘加在不同平台允许少量舍入差。
        assert!(
            (actual / expected - 1.).abs() < 1e-13,
            "{actual} != {expected}"
        );
    }

    #[test]
    fn phase_selection_and_pressure_shift() -> Result<(), MaterialError> {
        let solid = ModifiedTait {
            at_transition: TransitionSide::Solid,
            ..MODEL
        };
        // 100 MPa 使相界上移 20 K，此时压缩对数为 ln(2)，转变项指数为零。
        let factor = 1. - 0.0894 * std::f64::consts::LN_2;
        close(MODEL.specific_volume(420., 1e8)?, 0.00102 * factor);
        close(
            solid.specific_volume(420., 1e8)?,
            0.00082 * factor + 0.00005,
        );
        close(
            MODEL.specific_volume(420_f64.next_down(), 1e8)?,
            solid.specific_volume(420., 1e8)?,
        );
        close(
            solid.specific_volume(420_f64.next_up(), 1e8)?,
            MODEL.specific_volume(420., 1e8)?,
        );
        close(MODEL.density(400., 0.)?, 1000.);
        close(
            MODEL.specific_volume(380., 0.)?,
            0.00078 + 0.00005 / std::f64::consts::E,
        );
        Ok(())
    }

    #[test]
    fn noninteger_boundary_uses_rounded_temperature() -> Result<(), MaterialError> {
        // 400 + 0.2 在 f64 中舍入到 400.2。先减 400 再比较会落在另一侧。
        let boundary = 400.2_f64;
        let value = MODEL.specific_volume(boundary, 1e6)?;
        close(value, MODEL.specific_volume(boundary.next_up(), 1e6)?);
        assert!(value > MODEL.specific_volume(boundary.next_down(), 1e6)?);
        Ok(())
    }

    #[test]
    fn pressure_scale_depends_on_temperature_and_phase() -> Result<(), MaterialError> {
        let model = ModifiedTait {
            melt: TaitBranch {
                b3_pa: 2e8,
                b4_per_k: std::f64::consts::LN_2 / 100.,
                ..MELT
            },
            ..MODEL
        };
        // 升温 100 K 使熔体压力尺度减半，恰好等于输入压力。
        close(
            model.specific_volume(500., 1e8)?,
            0.0011 * (1. - 0.0894 * std::f64::consts::LN_2),
        );
        let cancelled = ModifiedTait {
            at_transition: TransitionSide::Solid,
            b7_m3_per_kg: -MODEL.solid.b1_m3_per_kg,
            ..MODEL
        };
        assert_eq!(
            cancelled.specific_volume(400., 0.),
            Err(MaterialError::NumericRange)
        );
        Ok(())
    }

    #[test]
    fn opposite_pressure_and_temperature_scales_cancel() -> Result<(), MaterialError> {
        // p/b3 分别上溢和下溢。温差为 100 K，温度修正后两组 p/B 都为 1。
        for (p, b3, power) in [(1e100, 1e-300, -4.), (1e-300, 1e100, 4.)] {
            let model = ModifiedTait {
                b6_k_per_pa: 0.,
                melt: TaitBranch {
                    b3_pa: b3,
                    b4_per_k: power * std::f64::consts::LN_10,
                    ..MELT
                },
                ..MODEL
            };
            close(
                model.specific_volume(500., p)?,
                0.0011 * (1. - 0.0894 * std::f64::consts::LN_2),
            );
        }
        Ok(())
    }

    #[test]
    fn transition_amplitude_offsets_large_exponent() -> Result<(), MaterialError> {
        // 温差为 −100 K，exp(710) 本身上溢，乘上 exp(−700) 后应为 exp(10)。
        let model = ModifiedTait {
            b7_m3_per_kg: (-700_f64).exp(),
            b8_per_k: -7.1,
            ..MODEL
        };
        let actual = model.specific_volume(300., 0.)?;
        // 对数约为 700，允许其末位舍入误差经指数还原放大。
        assert!((actual / (0.0007 + 10_f64.exp()) - 1.).abs() < 2e-12);
        Ok(())
    }

    #[test]
    fn inactive_terms_do_not_overflow() -> Result<(), MaterialError> {
        let model = ModifiedTait {
            b7_m3_per_kg: 0.,
            b8_per_k: -f64::MAX,
            solid: TaitBranch {
                b4_per_k: -f64::MAX,
                ..MODEL.solid
            },
            ..MODEL
        };
        close(model.specific_volume(300., 0.)?, 0.0007);
        Ok(())
    }

    #[test]
    fn rejects_invalid_state_coefficients_and_extrapolation() {
        assert_eq!(
            MODEL.density(0., 0.),
            Err(MaterialError::InvalidInput("temperature_k"))
        );
        assert_eq!(
            MODEL.specific_volume(350., -1.),
            Err(MaterialError::InvalidInput("pressure_pa"))
        );
        let invalid = ModifiedTait {
            solid: TaitBranch {
                b3_pa: f64::NAN,
                ..MODEL.solid
            },
            ..MODEL
        };
        assert_eq!(
            invalid.density(500., 0.),
            Err(MaterialError::InvalidParameter("solid.b3_pa"))
        );
        assert_eq!(
            MODEL.specific_volume(400., 1e15),
            Err(MaterialError::NumericRange)
        );
        let tiny = ModifiedTait {
            melt: TaitBranch {
                b1_m3_per_kg: f64::from_bits(1),
                ..MELT
            },
            ..MODEL
        };
        assert_eq!(tiny.density(400., 0.), Err(MaterialError::NumericRange));
    }
}
