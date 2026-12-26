//! 三维对称应力张量的标量后处理。所有分量及结果使用同一应力单位。

use std::fmt;

/// 正交坐标系下的 Cauchy 应力。非对角分量直接填入真实剪应力，不乘以二。
#[derive(Clone, Copy)]
pub struct SymmetricStress {
    /// x 向正应力。
    pub xx: f64,
    /// y 向正应力。
    pub yy: f64,
    /// z 向正应力。
    pub zz: f64,
    /// xy 分量，等于 yx。
    pub xy: f64,
    /// yz 分量，等于 zy。
    pub yz: f64,
    /// xz 分量，等于 zx。
    pub xz: f64,
}

/// 应力分量或计算结果超出有效范围。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 非有限分量的字段名。
    NonFinite(&'static str),
    /// 等效应力超过有限浮点数范围。
    NumericRange,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite(name) => write!(f, "non-finite stress component {name}"),
            Self::NumericRange => f.write_str("equivalent stress outside numeric range"),
        }
    }
}

impl std::error::Error for Error {}

impl SymmetricStress {
    fn validate(&self) -> Result<(), Error> {
        for (name, value) in [
            ("xx", self.xx),
            ("yy", self.yy),
            ("zz", self.zz),
            ("xy", self.xy),
            ("yz", self.yz),
            ("xz", self.xz),
        ] {
            if !value.is_finite() {
                return Err(Error::NonFinite(name));
            }
        }
        Ok(())
    }

    /// 返回迹的三分之一。沿用输入的拉压符号约定。
    ///
    /// # Errors
    /// 任一张量分量非有限时返回 [Error::NonFinite]。
    #[inline]
    pub fn mean_normal(&self) -> Result<f64, Error> {
        // 前两项中较小的值可能被舍去，在第三项抵消大值后补回。
        let trace = |x: f64, y: f64, z: f64| {
            let sum = x + y;
            let low = if x.abs() >= y.abs() {
                (x - sum) + y
            } else {
                (y - sum) + x
            };
            (sum + z) + low
        };
        let sum = trace(self.xx, self.yy, self.zz);
        // 有限的迹已排除非有限正应力，剪应力仍需单独检查。
        if sum.is_finite() && [self.xy, self.yz, self.xz].into_iter().all(f64::is_finite) {
            Ok(sum / 3.)
        } else {
            self.validate()?;
            // 迹可能溢出，均值始终位于三个正应力的范围内。
            Ok(trace(self.xx * 0.25, self.yy * 0.25, self.zz * 0.25) / 0.75)
        }
    }

    /// 返回非负的 von Mises 等效应力。各向相同的静水应力不影响结果。
    ///
    /// # Errors
    /// 任一分量非有限或等效应力越界时返回错误。
    #[inline]
    pub fn von_mises(&self) -> Result<f64, Error> {
        let a = self.xx - self.yy;
        let b = self.yy - self.zz;
        let c = self.zz - self.xx;
        let shear = self.xy * self.xy + self.yz * self.yz + self.xz * self.xz;
        let squared = 0.5 * (a * a + b * b + c * c) + 3. * shear;
        // 所有分量参与平方和，任一非有限值都会传播到结果。
        if squared.is_normal() {
            Ok(squared.sqrt())
        } else {
            self.scaled_von_mises()
        }
    }

    fn scaled_von_mises(&self) -> Result<f64, Error> {
        self.validate()?;
        // 三个正应力排序后的相邻差为 a、b。正应力差的平方和的一半为 a² + ab + b²，
        // 避免迹的平方相消，也无需形成可能溢出的最大跨度 a + b。
        let lo = self.xx.min(self.yy);
        let hi = self.xx.max(self.yy);
        let mid = self.zz.clamp(lo, hi);
        let terms = [
            mid - lo.min(self.zz),
            hi.max(self.zz) - mid,
            self.xy,
            self.yz,
            self.xz,
        ];
        // 仅按应力差和剪应力缩放，保留大静水应力下的微小剪切。
        let scale = terms.into_iter().map(f64::abs).fold(0., f64::max);
        if scale == 0. {
            return Ok(0.);
        }
        // 接近上界时用二的整数次幂缩放，避免除法舍入使回乘溢出。
        let scale = if scale > f64::MAX / 2. {
            2_f64.powi(1023)
        } else {
            scale
        };
        let [a, b, x, y, z] = terms.map(|v| v / scale);
        let result = scale * (a * a + a * b + b * b + 3. * (x * x + y * y + z * z)).sqrt();
        if result.is_finite() {
            Ok(result)
        } else {
            Err(Error::NumericRange)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 右手直角坐标系，单位 MPa。
    const ZERO: SymmetricStress = SymmetricStress {
        xx: 0.,
        yy: 0.,
        zz: 0.,
        xy: 0.,
        yz: 0.,
        xz: 0.,
    };

    #[test]
    fn uniaxial_stress_is_rotation_invariant() -> Result<(), Error> {
        let axial = SymmetricStress { xx: -12., ..ZERO };
        // 在 xy 平面内旋转 45°，法向和剪切分量的绝对值均减半。
        let rotated = SymmetricStress {
            xx: -6.,
            yy: -6.,
            xy: -6.,
            ..ZERO
        };
        for stress in [axial, rotated] {
            assert_eq!(stress.mean_normal()?, -4.);
            assert_eq!(stress.von_mises()?, 12.);
        }
        Ok(())
    }

    #[test]
    fn mixed_stress_is_consistent_across_scales() -> Result<(), Error> {
        for unit in [1e-300, 1., 1e300] {
            let stress = SymmetricStress {
                xx: 3. * unit,
                yy: unit,
                zz: -2. * unit,
                xy: -unit,
                yz: 2. * unit,
                xz: -3. * unit,
            };
            // 正应力与剪应力分别贡献 19 和 42，允许两种求值顺序的末位差异。
            assert!((stress.von_mises()? / unit - 61_f64.sqrt()).abs() < 1e-14);
        }
        Ok(())
    }

    #[test]
    fn hydrostatic_load_preserves_small_shear() -> Result<(), Error> {
        let m = f64::MAX;
        let hydro = SymmetricStress {
            xx: m,
            yy: m,
            zz: m,
            ..ZERO
        };
        assert_eq!(hydro.mean_normal()?, m);
        assert_eq!(hydro.von_mises()?, 0.);
        for shear in [1e-300, -2., 1e300] {
            let stress = SymmetricStress { yz: shear, ..hydro };
            // 纯剪切为 √3 倍，允许缩放、开方与除法产生的末位舍入。
            assert!((stress.von_mises()? / shear.abs() - 3_f64.sqrt()).abs() < 1e-14);
        }
        let opposite = SymmetricStress {
            xx: m,
            yy: 3.,
            zz: -m,
            ..ZERO
        };
        assert_eq!(opposite.mean_normal()?, 1.);
        assert_eq!(opposite.von_mises(), Err(Error::NumericRange));
        Ok(())
    }

    #[test]
    fn normal_span_may_exceed_finite_range() -> Result<(), Error> {
        let near_limit = SymmetricStress {
            xx: 4.6740021506420205e306,
            xy: 1.0375477462942255e308,
            ..ZERO
        };
        assert!(near_limit.von_mises()? >= f64::MAX.next_down());
        let v = f64::MAX * 0.55;
        let stress = SymmetricStress {
            xx: v,
            zz: -v,
            ..ZERO
        };
        assert!((stress.von_mises()? / v - 3_f64.sqrt()).abs() < 1e-14);
        Ok(())
    }

    #[test]
    fn invalid_component_is_named() {
        let multiple = SymmetricStress {
            yy: f64::INFINITY,
            xy: f64::NAN,
            ..ZERO
        };
        assert_eq!(multiple.mean_normal(), Err(Error::NonFinite("yy")));
        assert_eq!(multiple.von_mises(), Err(Error::NonFinite("yy")));
        for xz in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let stress = SymmetricStress { xz, ..ZERO };
            assert_eq!(stress.mean_normal(), Err(Error::NonFinite("xz")));
            assert_eq!(stress.von_mises(), Err(Error::NonFinite("xz")));
        }
    }
}
