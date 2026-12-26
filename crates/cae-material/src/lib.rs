//! 材料物性计算。黏度与比容模型直接使用 SI 单位，不隐式平移压力或裁剪输出。
//! 温度表可使用其他单位，查询坐标和表中坐标须采用同一标度。
//!
//! ```
//! use cae_material::PropertyTable;
//!
//! // 比热容 J/(kg·K) 对温度 K 积分得到单位质量焓差 J/kg。
//! let cp = PropertyTable::new(&[300., 400., 500.], &[1000., 1200., 1800.])?;
//! assert_eq!(cp.value(350.)?, 1100.);
//! assert_eq!(cp.integral(300., 500.)?, 260_000.);
//! # Ok::<(), cae_material::MaterialError>(())
//! ```

use std::fmt;

mod pvt;
mod table;
mod viscosity;

pub use pvt::{ModifiedTait, TaitBranch, TransitionSide};
pub use table::PropertyTable;
pub use viscosity::{CrossWlf, ModifiedCross};

/// 物性模型的参数、状态或数值范围错误。表中行号从零开始。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MaterialError {
    /// 模型系数不在允许范围内，携带字段名。
    InvalidParameter(&'static str),
    /// 查询状态超出定义域，携带输入名。
    InvalidInput(&'static str),
    /// WLF 温度分母非正。
    WlfDenominator,
    /// 表为空或两列长度不符合模型约定。
    TableLength { knots: usize, values: usize },
    /// 该行的坐标非有限或没有严格递增。
    InvalidKnot { index: usize },
    /// 该行的物性值非有限。
    InvalidValue { index: usize },
    /// 数值计算越界，或模型未给出正且有限的黏度、比容或密度。
    NumericRange,
}

impl fmt::Display for MaterialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidParameter(name) => write!(f, "invalid material parameter {name}"),
            Self::InvalidInput(name) => write!(f, "invalid material input {name}"),
            Self::WlfDenominator => f.write_str("nonpositive WLF denominator"),
            Self::TableLength { knots, values } => write!(
                f,
                "invalid property table lengths ({knots} knots, {values} values)"
            ),
            Self::InvalidKnot { index } => write!(f, "invalid property knot at row {index}"),
            Self::InvalidValue { index } => write!(f, "invalid property value at row {index}"),
            Self::NumericRange => f.write_str("material calculation outside valid numeric range"),
        }
    }
}

impl std::error::Error for MaterialError {}

// 该范围内 exp 的结果始终为正规有限数，范围外先在对数域合并系数。
const DIRECT_EXP_LIMIT: f64 = 700.;

fn check_state(temperature_k: f64, pressure_pa: f64) -> Result<(), MaterialError> {
    if !temperature_k.is_finite() || temperature_k <= 0. {
        return Err(MaterialError::InvalidInput("temperature_k"));
    }
    if !pressure_pa.is_finite() || pressure_pa < 0. {
        return Err(MaterialError::InvalidInput("pressure_pa"));
    }
    Ok(())
}

fn positive_result(value: f64) -> Result<f64, MaterialError> {
    if value.is_finite() && value > 0. {
        Ok(value)
    } else {
        Err(MaterialError::NumericRange)
    }
}

fn parameter(name: &'static str, value: f64) -> Result<(), MaterialError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(MaterialError::InvalidParameter(name))
    }
}

fn positive_parameter(name: &'static str, value: f64) -> Result<(), MaterialError> {
    parameter(name, value)?;
    if value > 0. {
        Ok(())
    } else {
        Err(MaterialError::InvalidParameter(name))
    }
}
