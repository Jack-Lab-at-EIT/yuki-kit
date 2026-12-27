//! 稠密最小二乘、杠杆值、二次响应面与回归诊断。输入须使用一致单位。
//!
//! ```
//! use cae_fit::LeastSquares;
//!
//! // 设计矩阵各行是 [1, x]。同一采样位置可以复用分解。
//! let model = LeastSquares::new(&[1., -1., 1., 0., 1., 1.], 2, 1e-12)?;
//! let beta = model.solve(&[1., 3., 5.])?;
//! assert!((beta[0] - 3.).abs() < 1e-12);
//! assert!((beta[1] - 2.).abs() < 1e-12);
//! # Ok::<(), cae_fit::Error>(())
//! ```
pub mod diagnostics;

mod qr;
pub mod quadratic;

pub use qr::LeastSquares;

/// 输入与求解错误。所有下标从零开始。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 空输入、列数不符、欠定系统或向量长度不匹配。
    InvalidShape,
    /// 相对阈值必须是 0 和 1 之间的有限数，不含端点。
    InvalidTolerance,
    /// 设计矩阵中有非有限值。
    NonFiniteDesign { row: usize, column: usize },
    /// 观测值非有限。
    NonFiniteResponse { index: usize },
    /// 因素非有限。
    NonFiniteFactor { index: usize },
    /// 系数非有限。
    NonFiniteCoefficient { index: usize },
    /// 给定阈值下能分辨的独立列数不足。
    RankDeficient { rank: usize },
    /// 中间值或输出超出数值范围。
    NumericRange,
    /// 所需数组过大或内存不足。
    Capacity,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidShape => f.write_str("incompatible fitting dimensions"),
            Self::InvalidTolerance => {
                f.write_str("relative tolerance must be between zero and one")
            }
            Self::NonFiniteDesign { row, column } => {
                write!(f, "nonfinite design entry at ({row}, {column})")
            }
            Self::NonFiniteResponse { index } => write!(f, "nonfinite response at {index}"),
            Self::NonFiniteFactor { index } => write!(f, "nonfinite factor at {index}"),
            Self::NonFiniteCoefficient { index } => write!(f, "nonfinite coefficient at {index}"),
            Self::RankDeficient { rank } => {
                write!(f, "insufficient independent columns, numerical rank {rank}")
            }
            Self::NumericRange => f.write_str("fit outside numeric range"),
            Self::Capacity => f.write_str("cannot allocate fitting storage"),
        }
    }
}
impl std::error::Error for Error {}

fn reserve<T>(n: usize) -> Result<Vec<T>, Error> {
    let mut values = Vec::new();
    values.try_reserve_exact(n).map_err(|_| Error::Capacity)?;
    Ok(values)
}

// 量级悬殊的项相消后，补回累加时被舍去的低位。
#[derive(Default)]
struct CompensatedSum {
    sum: f64,
    correction: f64,
}

impl CompensatedSum {
    fn add(&mut self, term: f64) {
        let sum = self.sum;
        let next = sum + term;
        self.correction += if sum.abs() >= term.abs() {
            (sum - next) + term
        } else {
            (term - next) + sum
        };
        self.sum = next;
    }

    fn total(self) -> f64 {
        self.sum + self.correction
    }
}

fn compensated_sum(terms: impl Iterator<Item = f64>) -> f64 {
    let mut sum = CompensatedSum::default();
    for term in terms {
        sum.add(term);
    }
    sum.total()
}
